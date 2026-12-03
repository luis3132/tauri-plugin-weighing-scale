//! Bytes written as text in a driver.
//!
//! Drivers are JSON, and JSON strings are Unicode. A driver writes bytes as characters
//! from U+0000 to U+00FF (Latin-1), so `"\u0002W\r"` is the bytes `02 57 0D`.

use crate::error::DriverError;

/// Converts a driver string to bytes. Every character must be in U+0000..=U+00FF.
pub fn from_text(text: &str) -> Result<Vec<u8>, String> {
    text.chars()
        .map(|c| {
            u8::try_from(u32::from(c))
                .map_err(|_| format!("character {c:?} is not a byte (U+0000..U+00FF)"))
        })
        .collect()
}

pub(crate) fn from_text_in(id: &str, what: &str, text: &str) -> Result<Vec<u8>, DriverError> {
    from_text(text).map_err(|msg| DriverError::invalid(id, format!("{what}: {msg}")))
}

/// Converts bytes back to the driver's text form (Latin-1).
pub fn to_text(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| b as char).collect()
}

/// Shows bytes for people: printable ASCII as is, control bytes by name (`[STX]`), the rest in hex (`[xFF]`).
pub fn show(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        match control_name(b) {
            Some(name) => {
                out.push('[');
                out.push_str(name);
                out.push(']');
            }
            None if (0x20..=0x7E).contains(&b) => out.push(b as char),
            None => out.push_str(&format!("[x{b:02X}]")),
        }
    }
    out
}

/// Shows bytes in hex: `02 30 31 0D`.
pub fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn control_name(b: u8) -> Option<&'static str> {
    Some(match b {
        0x00 => "NUL",
        0x01 => "SOH",
        0x02 => "STX",
        0x03 => "ETX",
        0x04 => "EOT",
        0x05 => "ENQ",
        0x06 => "ACK",
        0x07 => "BEL",
        0x08 => "BS",
        0x09 => "TAB",
        0x0A => "LF",
        0x0D => "CR",
        0x10 => "DLE",
        0x11 => "DC1",
        0x12 => "DC2",
        0x13 => "DC3",
        0x14 => "DC4",
        0x15 => "NAK",
        0x18 => "CAN",
        0x1B => "ESC",
        0x7F => "DEL",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_show() {
        let b = from_text("\u{2}W\r\u{FF}").unwrap();
        assert_eq!(b, vec![0x02, b'W', 0x0D, 0xFF]);
        assert_eq!(to_text(&b), "\u{2}W\r\u{FF}");
        assert_eq!(show(&b), "[STX]W[CR][xFF]");
        assert_eq!(hex(&b), "02 57 0D FF");
        assert!(from_text("€").is_err());
    }
}
