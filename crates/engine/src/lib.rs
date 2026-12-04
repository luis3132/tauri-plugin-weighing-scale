//! Reads weighing scales from protocol drivers written as data.
//!
//! A driver (`drivers/<id>.json`) says how to talk to one kind of scale: the serial settings,
//! how to ask for the weight, how to cut and read the answer, its checksum, how to recognise the
//! scale and how a simulated scale answers. The engine does the rest, through any [`Port`].
//!
//! ```
//! use std::sync::Arc;
//! use weighing_scale_engine::{Driver, ScaleState, Session, SimulatedPort};
//!
//! let driver = Arc::new(Driver::from_json(include_str!("../../../drivers/systel-passer-w.json")).unwrap());
//! let mut port = SimulatedPort::new(driver.clone(), ScaleState { weight_kg: 1.25, stable: true, ..Default::default() });
//! let reading = Session::new(driver).read(&mut port).unwrap();
//! assert_eq!(reading.weight.unwrap().kg, 1.25);
//! ```

pub mod bytes;
#[cfg(feature = "catalog")]
pub mod catalog;
mod driver;
mod error;
mod parse;
mod session;
mod sim;
pub mod template;

pub use driver::*;
pub use error::{DriverError, ParseError, SessionError};
pub use parse::{Parser, Reading, Weight};
pub use session::{Port, Session};
pub use sim::{ScaleState, SimulatedPort, Simulator, quantize};
