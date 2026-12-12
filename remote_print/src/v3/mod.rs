use std::{
    collections::HashMap,
    io::ErrorKind,
    mem,
    net::{Ipv4Addr, SocketAddr, TcpStream},
    sync::{
        Arc,
        mpsc::{self, Sender},
    },
    thread,
    time::Duration,
};

use anyhow::{Context, Result, bail};
use clone_macro::clone;
use parking_lot::{Mutex, MutexGuard};
use rand::{Rng, rng};
use tracing::{info, trace, warn};
use tungstenite::Error;
use ureq::unversioned::multipart::{Form, Part};

use crate::{
    Response,
    client::{self, CameraState, TransferState},
    epoch,
    v3::{
        commands::{Cmd, send_command},
        status::{
            Attributes, DiscoveryResponse, ErrorMessage, Message, NoticeMessage, ResponseMessage,
            State, UploadResponse,
        },
    },
};

pub mod commands;
pub mod status;

const VIDEO_STREAM_CMD: u16 = 386;

/// Printers may report the stream with a placeholder or relative address,
/// make sure it points at the printer.
fn stream_url(url: &str, ip: Ipv4Addr) -> String {
    if url.contains("://") {
        url.to_owned()
    } else {
        format!("rtsp://{}", url.trim_start_matches('/')).replace("${ipaddr}", &ip.to_string())
    }
}

type PrintCompletion = Arc<Mutex<Box<dyn FnMut(&client::Client) + Send>>>;

pub struct RemotePrintV3 {
    clients: Arc<Mutex<HashMap<String, Client>>>,
    print_completion: PrintCompletion,
}

pub struct Client {
    pub attributes: Option<Attributes>,
    pub status: Option<State>,
    pub transfer: TransferState,
    pub camera: CameraState,

    pub ip: Ipv4Addr,
    pub last_update: i64,
    pub pending_removal: bool,
    pub sender: Sender<Cmd>,
    was_printing: bool,
    /// A viewer slot was already released for the pending camera request.
    camera_retried: bool,
}

impl RemotePrintV3 {
    pub(crate) fn new(
        print_completion: impl FnMut(&client::Client) + Send + Sync + 'static,
    ) -> Self {
        Self {
            clients: Arc::new(Mutex::new(HashMap::new())),
            print_completion: Arc::new(Mutex::new(Box::new(print_completion))),
        }
    }

    pub(crate) fn connect_printer(&self, response: Response<DiscoveryResponse>) -> Result<()> {
        let machine_name = &response.data.machine_name;
        let mainboard_id = response.data.mainboard_id.clone();
        info!("Got status from `{machine_name}`",);

        if self.clients.lock().contains_key(&mainboard_id) {
            warn!("Printer `{mainboard_id}` already connected.",);
            return Ok(());
        }

        let ip = response.data.mainboard_ip.parse::<Ipv4Addr>().unwrap();
        let addr = SocketAddr::new(ip.into(), 3030);
        let stream = TcpStream::connect_timeout(&addr, Duration::from_secs(5))?;

        // Needed for elegoo-homeassistant proxy support
        let url = if response.data.proxy {
            format!("ws://{ip}:3030/websocket?id={mainboard_id}")
        } else {
            format!("ws://{ip}:3030/websocket")
        };

        let (mut socket, rsp) = tungstenite::client(url, stream)?;

        // note that the socket must only be configured after the websocket
        // handshake as tungstenite assumes blocking sockets. this was not fun
        // to figure out :sob:
        socket
            .get_ref()
            .set_read_timeout(Some(Duration::from_secs(1)))?;
        trace!("Websocket connected: {rsp:?}");

        let (tx, rx) = mpsc::channel();
        tx.send(Cmd::RefreshStatus).unwrap();
        tx.send(Cmd::RefreshAttributes).unwrap();

        self.clients
            .lock()
            .insert(mainboard_id.clone(), Client::new(ip, tx));

        thread::spawn(clone!(
            [{ self.clients } as clients, { self.print_completion }
                as print_completion],
            move || {
                // Camera requests awaiting an answer: request id → start or stop.
                let mut video_requests = HashMap::<String, bool>::new();
                loop {
                    while let Ok(command) = rx.try_recv() {
                        let video = match &command {
                            Cmd::VideoStream { enable } => Some(*enable),
                            _ => None,
                        };
                        let request = send_command(&mut socket, &mainboard_id, command);
                        if let Some(enable) = video {
                            video_requests.insert(request, enable);
                        }
                    }

                    {
                        let mut clients = clients.lock();
                        if clients
                            .get(&mainboard_id)
                            .map(|x| x.pending_removal)
                            .unwrap_or_default()
                        {
                            clients.remove(&mainboard_id);
                            socket.close(None).unwrap();
                        }
                    }

                    match socket.read() {
                        Ok(message) => {
                            let text = match message.to_text() {
                                Ok(x) => x,
                                Err(e) => {
                                    warn!("Failed to convert message to text: {e:?}");
                                    continue;
                                }
                            };

                            trace!("text: {text:?}");

                            // Ignore heartbeat msgs
                            if matches!(text, "ping" | "pong") {
                                continue;
                            }

                            if let Ok(message) = serde_json::from_str::<Message>(text) {
                                trace!("message: {message:?}");
                                let mut clients = clients.lock();
                                let client = clients.get_mut(&mainboard_id).unwrap();

                                if let Some(attributes) = message.attributes {
                                    trace!("Got attributes");
                                    client.attributes = Some(attributes);
                                }

                                if let Some(status) = message.status {
                                    trace!("Got status");
                                    let is_printing = status.print_info.status.is_printing();
                                    client.status = Some(status);

                                    if mem::replace(&mut client.was_printing, is_printing)
                                        && !is_printing
                                        && let Some(client) = client::Client::from_v3(client)
                                    {
                                        print_completion.lock()(&client)
                                    }
                                }
                            } else if let Ok(response) =
                                serde_json::from_str::<ResponseMessage>(text)
                            {
                                let (cmd, ack) = (response.data.cmd, response.data.data.ack);
                                // Answers to "stop" also carry the stream
                                // address, so go by what was asked for.
                                let enable = video_requests.remove(&response.data.request_id);
                                if cmd == VIDEO_STREAM_CMD
                                    && enable == Some(true)
                                    && let Some(client) = clients.lock().get_mut(&mainboard_id)
                                    && client.camera == CameraState::Requested
                                {
                                    let url = response.data.data.video_url.unwrap_or_default();
                                    client.camera = match ack {
                                        0 if !url.is_empty() => CameraState::Streaming {
                                            url: stream_url(&url, ip),
                                        },
                                        // The printer keeps counting viewers that never
                                        // said goodbye (e.g. the app was closed while
                                        // streaming). Release one slot and try again.
                                        1 if !client.camera_retried => {
                                            client.camera_retried = true;
                                            let _ = client
                                                .sender
                                                .send(Cmd::VideoStream { enable: false });
                                            let _ = client
                                                .sender
                                                .send(Cmd::VideoStream { enable: true });
                                            CameraState::Requested
                                        }
                                        // Still refused: the stream itself is often
                                        // reachable anyway, so try its usual address.
                                        0 | 1 => CameraState::Streaming {
                                            url: format!("rtsp://{ip}:554/video"),
                                        },
                                        2 => CameraState::Failed {
                                            reason:
                                                "The printer reports that no camera is connected."
                                                    .into(),
                                        },
                                        code => CameraState::Failed {
                                            reason: format!(
                                                "The printer could not start the camera (code {code})."
                                            ),
                                        },
                                    };
                                }

                                if ack != 0 {
                                    warn!(
                                        "Printer `{mainboard_id}` rejected command {cmd} with {ack}"
                                    );
                                } else {
                                    trace!("Printer `{mainboard_id}` acknowledged command {cmd}");
                                }
                            } else if let Ok(error) = serde_json::from_str::<ErrorMessage>(text) {
                                warn!(
                                    "Printer `{mainboard_id}` reported error {:?}",
                                    error.data.data.error_code
                                );
                            } else if let Ok(notice) = serde_json::from_str::<NoticeMessage>(text) {
                                info!(
                                    "Printer `{mainboard_id}` notice (type {}): {:?}",
                                    notice.data.data.notice_type, notice.data.data.message
                                );
                            } else {
                                warn!("Failed to deserialize message: {text:?}");
                            }

                            if let Some(client) = clients.lock().get_mut(&mainboard_id) {
                                client.last_update = epoch();
                            }
                        }
                        Err(Error::Io(e))
                            if matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) =>
                        {
                            continue;
                        }
                        Err(Error::ConnectionClosed) => {
                            trace!("Connection to `{mainboard_id}` closed.");
                            break;
                        }
                        Err(e) => warn!("Socket error for `{mainboard_id}`: {e:?}"),
                    }
                }
            }
        ));

        Ok(())
    }

    pub fn clients(&self) -> MutexGuard<'_, HashMap<String, Client>> {
        self.clients.lock()
    }

    pub fn remove_printer(&self, mainboard: &str) -> Result<()> {
        self.clients.lock().remove(mainboard);
        Ok(())
    }

    pub fn upload(&self, mainboard: &str, data: Arc<Vec<u8>>, file: String) -> Result<()> {
        let mut clients = self.clients.lock();
        let client = clients.get_mut(mainboard).unwrap();
        client.transfer = TransferState::Transferring {
            file: file.clone(),
            size: data.len() as u32,
            downloaded: 0,
        };
        let ip = client.ip;
        drop(clients);

        let mainboard = mainboard.to_owned();
        thread::spawn(clone!([{ self.clients } as clients], move || {
            let result = upload_chunks(&clients, &mainboard, ip, &data, &file);

            let mut clients = clients.lock();
            if let Some(client) = clients.get_mut(&mainboard) {
                client.transfer = if result.is_ok() {
                    TransferState::Complete { file }
                } else {
                    TransferState::Failed { file }
                };
            }
        }));

        Ok(())
    }

    pub fn print(&self, mainboard: &str, filename: &str) -> Result<()> {
        let cmd = Cmd::StartPrinting {
            filename: filename.to_owned(),
            start_layer: 0,
        };
        self.send_cmd(mainboard, cmd)
    }

    pub fn pause_print(&self, mainboard: &str) -> Result<()> {
        self.send_cmd(mainboard, Cmd::PausePrinting)
    }

    pub fn resume_print(&self, mainboard: &str) -> Result<()> {
        self.send_cmd(mainboard, Cmd::ResumePrinting)
    }

    pub fn stop_print(&self, mainboard: &str) -> Result<()> {
        self.send_cmd(mainboard, Cmd::StopPrinting)
    }

    /// Asks the printer to start or stop its camera stream. The result shows
    /// up in the client's camera state once the printer answers.
    pub fn set_camera(&self, mainboard: &str, enable: bool) -> Result<()> {
        if let Some(client) = self.clients().get_mut(mainboard) {
            client.camera_retried = false;
            client.camera = if enable {
                CameraState::Requested
            } else {
                CameraState::Off
            };
        }
        self.send_cmd(mainboard, Cmd::VideoStream { enable })
    }

    /// Tells every printer with an active camera to stop streaming, so the
    /// viewer slot is given back. Returns whether anything was sent.
    pub fn release_cameras(&self) -> bool {
        let mut released = false;
        for client in self.clients().values_mut() {
            if client.camera != CameraState::Off {
                client.camera = CameraState::Off;
                released |= client
                    .sender
                    .send(Cmd::VideoStream { enable: false })
                    .is_ok();
            }
        }
        released
    }

    fn send_cmd(&self, mainboard: &str, cmd: Cmd) -> Result<()> {
        let clients = self.clients();
        let client = clients
            .get(mainboard)
            .with_context(|| format!("Printer `{mainboard}` is not connected."))?;
        client.sender.send(cmd).unwrap();
        Ok(())
    }
}

impl Client {
    fn new(ip: Ipv4Addr, sender: Sender<Cmd>) -> Self {
        Self {
            attributes: None,
            status: None,
            transfer: TransferState::None,
            camera: CameraState::Off,

            ip,
            last_update: 0,
            pending_removal: false,
            sender,
            was_printing: false,
            camera_retried: false,
        }
    }
}

fn upload_chunks(
    clients: &Mutex<HashMap<String, Client>>,
    mainboard: &str,
    ip: Ipv4Addr,
    data: &[u8],
    filename: &str,
) -> Result<()> {
    const CHUNK_SIZE: usize = 1024 * 1024;

    let md5 = format!("{:x}", md5::compute(data));
    let uuid = uuid_v4();
    let total_size = data.len();
    let total_size_str = total_size.to_string();
    let url = format!("http://{ip}:3030/uploadFile/upload");

    let mut offset = 0;
    while offset < total_size {
        let end = (offset + CHUNK_SIZE).min(total_size);
        let chunk = &data[offset..end];
        let offset_str = offset.to_string();

        let file = Part::bytes(chunk)
            .file_name(filename)
            .mime_str("application/octet-stream")?;
        let form = Form::new()
            .text("S-File-MD5", &md5)
            .text("Check", "1")
            .text("Offset", &offset_str)
            .text("Uuid", &uuid)
            .text("TotalSize", &total_size_str)
            .part("File", file);

        let mut response = ureq::post(&url).send(form)?;
        let body = response.body_mut().read_to_string()?;
        let upload = serde_json::from_str::<UploadResponse>(&body)?;
        if !upload.success {
            let messages = &upload.messages;
            bail!("Printer rejected file chunk at offset {offset}: {messages:?}");
        }

        offset = end;
        if let Some(client) = clients.lock().get_mut(mainboard)
            && let TransferState::Transferring { downloaded, .. } = &mut client.transfer
        {
            *downloaded = offset as u32;
        }
    }

    Ok(())
}

fn uuid_v4() -> String {
    let mut bytes = [0; 16];
    rng().fill_bytes(&mut bytes);

    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;

    let mut out = String::new();
    for (i, byte) in bytes.iter().enumerate() {
        matches!(i, 4 | 6 | 8 | 10).then(|| out.push('-'));
        out.push_str(&format!("{:02x}", byte));
    }

    out
}
