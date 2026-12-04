use serde::{Deserialize, Serialize};
use weighing_scale_engine::Reading;

/// A port a scale could be on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PortInfo {
    /// What to pass to `connect`: `/dev/ttyUSB0`, `COM3`… On Android, the USB device or Bluetooth address.
    pub name: String,
    pub kind: PortKind,
    /// USB vendor id, hex (`1A86`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vid: Option<String>,
    /// USB product id, hex.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pid: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub serial_number: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub manufacturer: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub product: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PortKind {
    Usb,
    Bluetooth,
    Pci,
    Network,
    Unknown,
}

/// The result of loading one driver.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DriverLoad {
    pub id: Option<String>,
    pub version: Option<u32>,
    /// Why it wasn't loaded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// The result of `update_drivers`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogUpdate {
    /// Release the catalog comes from.
    pub version: String,
    /// Each driver of the catalog: loaded, or why not (an error).
    pub drivers: Vec<DriverLoad>,
}

/// A scale found by `identify`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    pub port: String,
    pub driver_id: String,
    pub driver_name: String,
    pub driver_version: u32,
    /// The reading that proved it, when the driver needs one.
    pub reading: Option<Reading>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConnectionState {
    /// Opening the port.
    Connecting,
    /// Readings are coming.
    Connected,
    /// The port is open but the scale doesn't answer.
    Silent,
    /// The port can't be opened or was lost; it retries on its own.
    Disconnected,
}

/// How a connected scale is doing. Sent as the `weighing-scale://status` event when it changes.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScaleStatus {
    pub port: String,
    pub driver_id: String,
    pub state: ConnectionState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub last_reading: Option<Reading>,
}

/// Sent as the `weighing-scale://reading` event when the reading changes.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadingEvent {
    pub port: String,
    pub driver_id: String,
    pub reading: Reading,
}

pub const EVENT_READING: &str = "weighing-scale://reading";
pub const EVENT_STATUS: &str = "weighing-scale://status";
