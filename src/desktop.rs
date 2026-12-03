//! Desktop: serial ports (RS-232, USB-serial adapters, USB scales that show up as a serial port).

use std::io::{ErrorKind, Read, Write};
use std::time::Duration;

use serde::de::DeserializeOwned;
use serialport::{DataBits, FlowControl, Parity, SerialPort, SerialPortType, StopBits};
use tauri::{AppHandle, Runtime, plugin::PluginApi};
use weighing_scale_engine::{self as engine, Connection, Port};

use crate::models::{PortInfo, PortKind};
use crate::transport::{BoxPort, Transport};
use crate::{Error, Result};

pub fn init<R: Runtime, C: DeserializeOwned>(
    _app: &AppHandle<R>,
    _api: PluginApi<R, C>,
) -> Result<SerialTransport> {
    Ok(SerialTransport)
}

pub struct SerialTransport;

impl Transport for SerialTransport {
    fn list_ports(&self) -> Result<Vec<PortInfo>> {
        let ports = serialport::available_ports().map_err(|e| Error::Other(e.to_string()))?;
        let names: Vec<String> = ports.iter().map(|p| p.port_name.clone()).collect();
        Ok(ports
            .into_iter()
            // macOS lists each port twice; /dev/cu.* is the one to open.
            .filter(|p| {
                !(p.port_name.starts_with("/dev/tty.")
                    && names.contains(&p.port_name.replacen("/dev/tty.", "/dev/cu.", 1)))
            })
            .map(|p| match p.port_type {
                SerialPortType::UsbPort(u) => PortInfo {
                    name: p.port_name,
                    kind: PortKind::Usb,
                    vid: Some(format!("{:04X}", u.vid)),
                    pid: Some(format!("{:04X}", u.pid)),
                    serial_number: u.serial_number,
                    manufacturer: u.manufacturer,
                    product: u.product,
                },
                other => PortInfo {
                    name: p.port_name,
                    kind: match other {
                        SerialPortType::PciPort => PortKind::Pci,
                        SerialPortType::BluetoothPort => PortKind::Bluetooth,
                        _ => PortKind::Unknown,
                    },
                    vid: None,
                    pid: None,
                    serial_number: None,
                    manufacturer: None,
                    product: None,
                },
            })
            .collect())
    }

    fn open(&self, port: &str, c: &Connection) -> Result<BoxPort> {
        let open_error = |message: String| Error::Open {
            port: port.to_string(),
            message,
        };
        let data_bits = match c.data_bits {
            5 => DataBits::Five,
            6 => DataBits::Six,
            7 => DataBits::Seven,
            _ => DataBits::Eight,
        };
        let serial = serialport::new(port, c.baud_rate)
            .data_bits(data_bits)
            .parity(match c.parity {
                engine::Parity::None => Parity::None,
                engine::Parity::Even => Parity::Even,
                engine::Parity::Odd => Parity::Odd,
            })
            .stop_bits(if c.stop_bits == 2 {
                StopBits::Two
            } else {
                StopBits::One
            })
            .flow_control(match c.flow_control {
                engine::FlowControl::None => FlowControl::None,
                engine::FlowControl::Software => FlowControl::Software,
                engine::FlowControl::Hardware => FlowControl::Hardware,
            })
            .timeout(Duration::from_millis(100))
            .open()
            .map_err(|e| open_error(e.to_string()))?;
        Ok(Box::new(SerialPortAdapter(serial)))
    }
}

struct SerialPortAdapter(Box<dyn SerialPort>);

impl Port for SerialPortAdapter {
    fn write_all(&mut self, data: &[u8]) -> std::io::Result<()> {
        self.0.write_all(data)?;
        self.0.flush()
    }

    fn read(&mut self, buf: &mut [u8], timeout: Duration) -> std::io::Result<usize> {
        self.0
            .set_timeout(timeout.max(Duration::from_millis(1)))
            .map_err(std::io::Error::other)?;
        match self.0.read(buf) {
            Ok(n) => Ok(n),
            Err(e) if e.kind() == ErrorKind::TimedOut => Ok(0),
            Err(e) => Err(e),
        }
    }
}
