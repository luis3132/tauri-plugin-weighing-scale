//! Where the bytes come from. The engine talks to a [`Port`]; a transport lists and opens them:
//! the serial ports of the computer on desktop, the native side on Android and iOS.

use weighing_scale_engine::{Connection, Port};

use crate::Result;
use crate::models::PortInfo;

pub type BoxPort = Box<dyn Port + Send>;

pub trait Transport: Send + Sync + 'static {
    fn list_ports(&self) -> Result<Vec<PortInfo>>;
    fn open(&self, port: &str, connection: &Connection) -> Result<BoxPort>;
}
