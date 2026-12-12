use serde::{Deserialize, Serialize};
use serde_json::Value;
use serde_repr::Deserialize_repr;

use crate::Response;

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct Message {
    #[serde(rename = "MainboardID")]
    pub mainboard_id: String,
    pub time_stamp: u64,
    pub topic: String,

    pub attributes: Option<Attributes>,
    pub status: Option<State>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct DiscoveryResponse {
    pub name: String,
    pub machine_name: String,
    pub brand_name: String,
    #[serde(rename = "MainboardIP")]
    pub mainboard_ip: String,
    #[serde(rename = "MainboardID")]
    pub mainboard_id: String,
    pub protocol_version: String,
    pub firmware_version: String,

    #[serde(default)]
    pub proxy: bool,
}

/// Sent by the elegoo-homeassistant proxy server for legacy Saturn support
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct ProxyDiscoveryResponse {
    pub attributes: ProxyDiscoveryAttributes,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct ProxyDiscoveryAttributes {
    pub name: String,
    pub machine_name: String,
    pub brand_name: String,
    #[serde(rename = "MainboardIP")]
    pub mainboard_ip: String,
    #[serde(rename = "MainboardID")]
    pub mainboard_id: String,
    pub protocol_version: String,
    pub firmware_version: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct Attributes {
    pub name: String,
    pub machine_name: String,
    pub brand_name: String,
    pub protocol_version: String,
    pub firmware_version: String,
    pub capabilities: Vec<String>,
    pub support_file_type: Vec<String>,
    pub resolution: String,
    #[serde(rename = "XYZsize")]
    pub xyz_size: String,
    #[serde(rename = "MainboardIP")]
    pub mainboard_ip: String,
    #[serde(rename = "MainboardID")]
    pub mainboard_id: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct State {
    pub current_status: Vec<Status>,
    pub print_info: PrintState,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct PrintState {
    pub status: PrintStatus,
    pub current_layer: u32,
    pub total_layer: u32,
    pub current_ticks: u32,
    pub total_ticks: u32,
    pub error_number: PrintError,
    pub filename: String,
}

#[repr(u8)]
#[derive(Debug, Clone, PartialEq, Eq, Deserialize_repr, Serialize)]
pub enum PrintStatus {
    Idle = 0,
    Starting = 1,
    Lowering = 2,
    Exposing = 3,
    Retracting = 4,
    Pausing = 5,
    Paused = 6,
    Stopping = 7,
    Stopped = 8,
    Complete = 9,
    FileChecking = 10,
    /// Any state this client doesn't know about, so new firmware doesn't
    /// break status updates.
    #[serde(other)]
    Unknown = 255,
}

#[repr(u8)]
#[derive(Debug, Clone, PartialEq, Eq, Deserialize_repr, Serialize)]
pub enum PrintError {
    None = 0,
    IncorrectHash = 1,
    FileReadFailed = 2,
    InvalidResolution = 3,
    UnknownFormat = 4,
    UnknownModel = 5,
    #[serde(other)]
    Unknown = 255,
}

#[repr(u8)]
#[derive(Debug, Clone, PartialEq, Eq, Deserialize_repr, Serialize)]
pub enum Status {
    Idle = 0,
    Printing = 1,
    FileTransferring = 2,
    ExposureTesting = 3,
    DevicesTesting = 4,
    #[serde(other)]
    Unknown = 255,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct Command<T> {
    pub id: String,
    pub data: CommandData<T>,
    pub topic: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct CommandData<T> {
    pub cmd: u16,
    pub data: T,
    #[serde(rename = "RequestID")]
    pub request_id: String,
    #[serde(rename = "MainboardID")]
    pub mainboard_id: String,
    pub time_stamp: i64,
    pub from: u8,
}

/// Response to `sdcp/response/{MainboardID}`
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct ResponseMessage {
    pub data: ResponseData,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct ResponseData {
    pub cmd: u16,
    pub data: AckData,
    #[serde(rename = "RequestID", default)]
    pub request_id: String,
    #[serde(rename = "MainboardID")]
    pub mainboard_id: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct AckData {
    #[serde(default)]
    pub ack: u8,
    /// Set in the response to the video stream command.
    #[serde(default)]
    pub video_url: Option<String>,
}

/// Response to `sdcp/error/{MainboardID}`
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct ErrorMessage {
    pub data: ErrorEnvelopeData,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct ErrorEnvelopeData {
    pub data: ErrorData,
    #[serde(rename = "MainboardID")]
    pub mainboard_id: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct ErrorData {
    pub error_code: Value,
}

/// Response to `sdcp/notice/{MainboardID}`
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct NoticeMessage {
    pub data: NoticeEnvelopeData,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct NoticeEnvelopeData {
    pub data: NoticeData,
    #[serde(rename = "MainboardID")]
    pub mainboard_id: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct NoticeData {
    #[serde(rename = "Type")]
    pub notice_type: u8,
    pub message: Value,
}

/// Response to `POST /uploadFile/upload`
#[derive(Debug, Clone, Deserialize)]
pub struct UploadResponse {
    pub success: bool,
    #[serde(default)]
    pub messages: Value,
}

impl State {
    /// Short human readable description of what the printer is doing.
    pub fn description(&self) -> &'static str {
        let machine = |status: Status| self.current_status.contains(&status);

        match self.print_info.status {
            PrintStatus::Starting => "Preparing",
            PrintStatus::Lowering => "Printing (lowering)",
            PrintStatus::Exposing => "Printing (exposing)",
            PrintStatus::Retracting => "Printing (lifting)",
            PrintStatus::Pausing => "Pausing",
            PrintStatus::Paused => "Paused",
            PrintStatus::Stopping => "Stopping",
            PrintStatus::Stopped => "Stopped",
            PrintStatus::Complete => "Print complete",
            PrintStatus::FileChecking => "Checking file",
            PrintStatus::Idle | PrintStatus::Unknown => {
                if machine(Status::FileTransferring) {
                    "Receiving file"
                } else if machine(Status::ExposureTesting) {
                    "Exposure test"
                } else if machine(Status::DevicesTesting) {
                    "Self test"
                } else if machine(Status::Printing) {
                    "Printing"
                } else if machine(Status::Unknown) {
                    "Busy"
                } else {
                    "Idle"
                }
            }
        }
    }
}

impl PrintStatus {
    pub fn is_printing(&self) -> bool {
        matches!(
            self,
            Self::Starting
                | Self::Lowering
                | Self::Exposing
                | Self::Retracting
                | Self::Pausing
                | Self::Paused
                | Self::FileChecking
        )
    }
}

impl From<ProxyDiscoveryResponse> for DiscoveryResponse {
    fn from(proxy: ProxyDiscoveryResponse) -> Self {
        let attributes = proxy.attributes;
        DiscoveryResponse {
            name: attributes.name,
            machine_name: attributes.machine_name,
            brand_name: attributes.brand_name,
            mainboard_ip: attributes.mainboard_ip,
            mainboard_id: attributes.mainboard_id,
            protocol_version: attributes.protocol_version,
            firmware_version: attributes.firmware_version,
            proxy: true,
        }
    }
}

impl From<Response<ProxyDiscoveryResponse>> for Response<DiscoveryResponse> {
    fn from(response: Response<ProxyDiscoveryResponse>) -> Self {
        Response {
            id: response.id,
            data: response.data.into(),
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn video_stream_response() {
        let text = r#"{"Id":"x","Data":{"Cmd":386,"Data":{"Ack":0,"VideoUrl":"rtsp://192.168.1.50:554/video"},"RequestID":"1","MainboardID":"abc","TimeStamp":1},"Topic":"sdcp/response/abc"}"#;
        let response = serde_json::from_str::<ResponseMessage>(text).unwrap();
        assert_eq!(response.data.cmd, 386);
        assert_eq!(response.data.data.ack, 0);
        assert_eq!(
            response.data.data.video_url.as_deref(),
            Some("rtsp://192.168.1.50:554/video")
        );

        // Plain acknowledgements have no url.
        let text = r#"{"Id":"x","Data":{"Cmd":129,"Data":{"Ack":0},"RequestID":"1","MainboardID":"abc","TimeStamp":1},"Topic":"sdcp/response/abc"}"#;
        let response = serde_json::from_str::<ResponseMessage>(text).unwrap();
        assert_eq!(response.data.data.video_url, None);
    }

    #[test]
    fn status_descriptions() {
        let state = |machine: &str, print: u8| {
            let text = format!(
                r#"{{"CurrentStatus":{machine},"PrintInfo":{{"Status":{print},"CurrentLayer":3,"TotalLayer":10,"CurrentTicks":5,"TotalTicks":50,"ErrorNumber":0,"Filename":"a.goo"}}}}"#
            );
            serde_json::from_str::<State>(&text).unwrap()
        };

        assert_eq!(state("[0]", 0).description(), "Idle");
        assert_eq!(state("[1]", 1).description(), "Preparing");
        assert_eq!(state("[1]", 3).description(), "Printing (exposing)");
        assert_eq!(state("[1]", 6).description(), "Paused");
        assert_eq!(state("[2]", 0).description(), "Receiving file");
        // States added by newer firmware don't break parsing.
        assert_eq!(state("[1]", 42).description(), "Printing");
        assert_eq!(state("[9]", 0).description(), "Busy");
    }
}
