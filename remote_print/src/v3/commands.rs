use std::net::TcpStream;

use rand::{RngExt, rng};
use serde::Serialize;
use serde_json::json;
use tungstenite::WebSocket;

use crate::{
    epoch,
    v3::status::{Command, CommandData},
};

/// Sends a command, returning the request id the printer will echo back.
pub fn send_command(socket: &mut WebSocket<TcpStream>, mainboard_id: &str, cmd: Cmd) -> String {
    let request_id = format!("{:X}", rng().random::<u64>());
    let message = serde_json::to_string(&Command {
        id: mainboard_id.to_owned(),
        data: CommandData {
            cmd: cmd.cmd(),
            data: cmd.data(),
            request_id: request_id.clone(),
            mainboard_id: mainboard_id.to_owned(),
            time_stamp: epoch(),
            from: 0,
        },
        topic: format!("sdcp/request/{mainboard_id}"),
    })
    .unwrap();
    socket
        .send(tungstenite::Message::Text(message.into()))
        .unwrap();
    request_id
}

pub enum Cmd {
    RefreshStatus,
    RefreshAttributes,
    StartPrinting {
        filename: String,
        start_layer: u32,
    },
    PausePrinting,
    StopPrinting,
    ResumePrinting,
    /// Turns the camera stream on or off, the response carries its URL.
    VideoStream {
        enable: bool,
    },
}

impl Cmd {
    pub fn cmd(&self) -> u16 {
        match self {
            Cmd::RefreshStatus => 0,
            Cmd::RefreshAttributes => 1,
            Cmd::StartPrinting { .. } => 128,
            Cmd::PausePrinting => 129,
            Cmd::StopPrinting => 130,
            Cmd::ResumePrinting => 131,
            Cmd::VideoStream { .. } => 386,
        }
    }

    pub fn data(&self) -> impl Serialize {
        match self {
            Cmd::RefreshStatus => json!({}),
            Cmd::RefreshAttributes => json!({}),
            Cmd::StartPrinting {
                filename,
                start_layer,
            } => json!({
                "Filename": filename,
                "StartLayer": start_layer
            }),
            Cmd::PausePrinting => json!({}),
            Cmd::StopPrinting => json!({}),
            Cmd::ResumePrinting => json!({}),
            Cmd::VideoStream { enable } => json!({ "Enable": *enable as u8 }),
        }
    }
}
