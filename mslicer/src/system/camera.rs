//! Live view of a printer camera.
//!
//! Printer cameras stream H.264 over RTSP. Decoding is left to an `ffmpeg`
//! process that writes raw RGBA frames to its standard output, which are then
//! shown as a texture.

use std::{
    io::{BufRead, BufReader, Read, Write},
    process::{Child, Command, Stdio},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use egui::{ColorImage, Context, TextureHandle, TextureOptions};
use parking_lot::Mutex;
use tracing::{info, warn};

/// Size frames are scaled to before being shown.
const WIDTH: usize = 960;
const HEIGHT: usize = 540;
const FRAME_RATE: u32 = 15;
/// How long to wait for the first frame before giving up.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
/// How long ffmpeg gets to shut down cleanly before it is killed.
const QUIT_TIMEOUT: Duration = Duration::from_millis(800);

const NO_FFMPEG: &str = "The live view needs ffmpeg, which could not be started.";
const NO_VIDEO: &str = "No video was received from the printer camera.";

#[derive(Default)]
struct Shared {
    /// Latest decoded frame, taken by the interface when it uploads it.
    frame: Option<Vec<u8>>,
    frames: u64,
    /// Last error line ffmpeg printed.
    last_log: Option<String>,
    ended: bool,
}

pub struct CameraFeed {
    url: String,
    child: Child,
    shared: Arc<Mutex<Shared>>,
    texture: Option<TextureHandle>,
    started: Instant,
}

pub enum FeedStatus<'a> {
    Connecting,
    Playing(&'a TextureHandle),
    Failed(String),
}

impl CameraFeed {
    /// Starts decoding a camera stream.
    pub fn start(url: &str) -> Result<Self, String> {
        let mut input = Vec::new();
        if url.starts_with("rtsp://") {
            // These printers only answer RTSP over UDP.
            input.extend(["-rtsp_transport", "udp"].map(String::from));
        }
        input.extend(["-i".to_owned(), url.to_owned()]);

        Self::spawn(url, &input)
    }

    fn spawn(url: &str, input: &[String]) -> Result<Self, String> {
        let filter = format!("fps={FRAME_RATE},scale={WIDTH}:{HEIGHT}");
        let mut args = ["-hide_banner", "-loglevel", "error"]
            .map(String::from)
            .to_vec();
        args.extend(["-fflags", "nobuffer", "-flags", "low_delay"].map(String::from));
        args.extend_from_slice(input);
        args.extend(
            [
                "-an", "-vf", &filter, "-pix_fmt", "rgba", "-f", "rawvideo", "-",
            ]
            .map(String::from),
        );

        let mut child = Command::new("ffmpeg")
            .args(&args)
            // Kept open so ffmpeg can be asked to quit, see `Drop`.
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|err| {
                warn!("Failed to start ffmpeg: {err}");
                NO_FFMPEG.to_owned()
            })?;
        info!("Started camera feed for {url}");

        let shared = Arc::new(Mutex::new(Shared::default()));

        let mut stdout = child.stdout.take().unwrap();
        thread::spawn({
            let shared = shared.clone();
            move || {
                let mut buffer = vec![0; WIDTH * HEIGHT * 4];
                while stdout.read_exact(&mut buffer).is_ok() {
                    let mut shared = shared.lock();
                    shared.frame = Some(buffer.clone());
                    shared.frames += 1;
                }
                shared.lock().ended = true;
            }
        });

        let stderr = child.stderr.take().unwrap();
        thread::spawn({
            let shared = shared.clone();
            move || {
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    // The decoder complains until the first key frame shows
                    // up, that is expected and not worth showing.
                    if !line.trim().is_empty() && !line.contains("[h264 @") {
                        shared.lock().last_log = Some(line);
                    }
                }
            }
        });

        Ok(Self {
            url: url.to_owned(),
            child,
            shared,
            texture: None,
            started: Instant::now(),
        })
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    /// Uploads the newest frame and reports the state of the feed.
    pub fn update(&mut self, ctx: &Context) -> FeedStatus<'_> {
        let (frame, frames, ended, last_log) = {
            let mut shared = self.shared.lock();
            (
                shared.frame.take(),
                shared.frames,
                shared.ended,
                shared.last_log.clone(),
            )
        };

        if let Some(frame) = frame {
            let image = ColorImage::from_rgba_unmultiplied([WIDTH, HEIGHT], &frame);
            match &mut self.texture {
                Some(texture) => texture.set(image, TextureOptions::LINEAR),
                None => {
                    let name = format!("camera-{}", self.url);
                    self.texture = Some(ctx.load_texture(name, image, TextureOptions::LINEAR));
                }
            }
        }

        if ended {
            let reason = last_log.unwrap_or_else(|| {
                if frames == 0 {
                    NO_VIDEO.to_owned()
                } else {
                    "The camera stream ended.".to_owned()
                }
            });
            return FeedStatus::Failed(reason);
        }

        match &self.texture {
            Some(texture) => FeedStatus::Playing(texture),
            None if self.started.elapsed() > CONNECT_TIMEOUT => FeedStatus::Failed(NO_VIDEO.into()),
            None => FeedStatus::Connecting,
        }
    }
}

impl Drop for CameraFeed {
    fn drop(&mut self) {
        // Ask ffmpeg to quit so it closes the stream properly. A killed
        // viewer keeps occupying one of the printer's few viewer slots.
        if let Some(mut stdin) = self.child.stdin.take() {
            let _ = stdin.write_all(b"q");
            let _ = stdin.flush();
        }

        let deadline = Instant::now() + QUIT_TIMEOUT;
        while Instant::now() < deadline {
            if !matches!(self.child.try_wait(), Ok(None)) {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }

        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod test {
    use super::*;

    fn ffmpeg_available() -> bool {
        Command::new("ffmpeg")
            .arg("-version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|x| x.success())
    }

    fn wait_for(feed: &mut CameraFeed, ctx: &Context, done: impl Fn(&FeedStatus) -> bool) -> bool {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(15) {
            if done(&feed.update(ctx)) {
                return true;
            }
            thread::sleep(Duration::from_millis(50));
        }
        false
    }

    #[test]
    fn decodes_frames() {
        if !ffmpeg_available() {
            return;
        }

        // A generated test pattern stands in for the camera.
        let input = ["-f", "lavfi", "-i", "testsrc=size=1280x720:rate=30"].map(String::from);
        let mut feed = CameraFeed::spawn("test", &input).unwrap();

        let ctx = Context::default();
        assert!(wait_for(&mut feed, &ctx, |x| matches!(
            x,
            FeedStatus::Playing(_)
        )));

        let FeedStatus::Playing(texture) = feed.update(&ctx) else {
            panic!("feed stopped playing");
        };
        assert_eq!(texture.size(), [WIDTH, HEIGHT]);
    }

    #[test]
    fn stops_cleanly() {
        if !ffmpeg_available() {
            return;
        }

        let input = ["-f", "lavfi", "-i", "testsrc=size=1280x720:rate=30"].map(String::from);
        let mut feed = CameraFeed::spawn("test", &input).unwrap();
        let ctx = Context::default();
        assert!(wait_for(&mut feed, &ctx, |x| matches!(
            x,
            FeedStatus::Playing(_)
        )));

        // Quits on request, well before the kill fallback.
        let start = Instant::now();
        drop(feed);
        assert!(start.elapsed() < QUIT_TIMEOUT);
    }

    #[test]
    fn reports_failure() {
        if !ffmpeg_available() {
            return;
        }

        let input = ["-i", "/nonexistent/camera"].map(String::from);
        let mut feed = CameraFeed::spawn("missing", &input).unwrap();

        let ctx = Context::default();
        assert!(wait_for(&mut feed, &ctx, |x| matches!(
            x,
            FeedStatus::Failed(_)
        )));
    }
}
