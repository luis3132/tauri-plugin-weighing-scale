//! Cutting frames out of the incoming bytes and reading them.

use regex::bytes::Captures;
use serde::{Deserialize, Serialize};

use crate::bytes;
use crate::driver::{ChecksumKind, CompiledResponse, Driver, GroupRule, Rule, Unit};
use crate::error::ParseError;

/// What the scale said.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reading {
    /// Missing in status-only responses (for example "in motion" without a number).
    pub weight: Option<Weight>,
    pub stable: bool,
    pub overload: bool,
    pub negative: bool,
    pub zero: bool,
    pub net: bool,
    /// Name of the driver response that matched.
    pub response: String,
    /// The frame, shown for people (`[STX]00012[CR]`).
    pub raw: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Weight {
    /// As the scale gave it, in `unit`.
    pub value: f64,
    pub unit: Unit,
    /// The same weight in kilograms.
    pub kg: f64,
    /// Decimals the scale gave.
    pub decimals: u32,
}

/// Accumulates incoming bytes and gives the frames they complete.
#[derive(Debug, Default, Clone)]
pub struct Parser {
    buf: Vec<u8>,
}

impl Parser {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn clear(&mut self) {
        self.buf.clear();
    }

    /// Bytes received but not yet part of a complete frame.
    pub fn pending(&self) -> &[u8] {
        &self.buf
    }

    /// Adds bytes and returns one result per complete frame.
    pub fn push(&mut self, driver: &Driver, data: &[u8]) -> Vec<Result<Reading, ParseError>> {
        self.buf.extend_from_slice(data);
        let mut out = Vec::new();
        let max = driver.def.framing.max_length;
        loop {
            if let Some(start) = &driver.start {
                match find(&self.buf, start) {
                    Some(i) => {
                        self.buf.drain(..i);
                    }
                    None => {
                        let keep = start.len() - 1;
                        let cut = self.buf.len().saturating_sub(keep);
                        self.buf.drain(..cut);
                        break;
                    }
                }
            }

            if let Some(len) = driver.def.framing.length {
                if self.buf.len() < len {
                    break;
                }
                let result = driver.parse_frame(&self.buf[..len]);
                match result {
                    Err(_) if driver.start.is_none() => {
                        // Out of step with the frames: move one byte and try again.
                        self.buf.drain(..1);
                    }
                    result => {
                        self.buf.drain(..len);
                        out.push(result);
                    }
                }
                continue;
            }

            // The end is searched after the start, so a start equal to an end isn't taken as the end.
            let from = driver.start.as_ref().map_or(0, Vec::len);
            let end = driver
                .ends
                .iter()
                .filter_map(|e| {
                    find(&self.buf[from.min(self.buf.len())..], e).map(|i| from + i + e.len())
                })
                .min();
            match end {
                Some(end) => {
                    let frame: Vec<u8> = self.buf.drain(..end).collect();
                    out.push(driver.parse_frame(&frame));
                }
                None => {
                    if self.buf.len() > max {
                        let cut = self.buf.len() - max;
                        self.buf.drain(..cut);
                    }
                    break;
                }
            }
        }
        out
    }
}

pub(crate) fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || hay.len() < needle.len() {
        return None;
    }
    hay.windows(needle.len()).position(|w| w == needle)
}

impl Driver {
    /// Reads one complete frame.
    pub fn parse_frame(&self, frame: &[u8]) -> Result<Reading, ParseError> {
        for r in &self.responses {
            let Some(caps) = r.regex.captures(frame) else {
                continue;
            };
            let whole = caps.get(0).expect("group 0");
            if whole.start() != 0 || whole.end() != frame.len() {
                continue;
            }
            return self.read_response(r, &caps, frame);
        }
        Err(ParseError::Unrecognized {
            frame: bytes::show(frame),
        })
    }

    fn read_response(
        &self,
        r: &CompiledResponse,
        caps: &Captures,
        frame: &[u8],
    ) -> Result<Reading, ParseError> {
        let group = |name: &str| caps.name(name).map(|m| m.as_bytes()).unwrap_or_default();

        if let Some(ck) = &r.def.checksum {
            let computed = match ck.kind {
                ChecksumKind::Xor => group(&ck.over).iter().fold(0u8, |a, b| a ^ b),
            };
            let received = group(&ck.value).first().copied().unwrap_or(0);
            if computed != received {
                return Err(ParseError::Checksum {
                    frame: bytes::show(frame),
                    computed,
                    received,
                });
            }
        }

        let weight = match &r.def.weight {
            None => None,
            Some(w) => {
                let text = bytes::to_text(group(&w.group));
                let bad = || ParseError::BadWeight {
                    frame: bytes::show(frame),
                    text: text.clone(),
                };
                let (mut value, decimals) = parse_number(&text, w.decimals).ok_or_else(bad)?;
                if let Some(sg) = &w.sign_group
                    && group(sg).contains(&b'-')
                {
                    value = -value.abs();
                }
                let unit = match &w.unit_group {
                    Some(ug) if !group(ug).is_empty() => {
                        Unit::from_text(&bytes::to_text(group(ug))).ok_or_else(bad)?
                    }
                    _ => self.def.unit,
                };
                Some(Weight {
                    value,
                    unit,
                    kg: round(value * unit.to_kg(), decimals + 3),
                    decimals,
                })
            }
        };

        let flag = |rule: &Option<Rule>| match rule {
            None => false,
            Some(Rule::Const(v)) => *v,
            Some(Rule::Group(g)) => group_rule(g, group(&g.group)),
        };
        let f = &r.def.flags;
        let negative = flag(&f.negative) || weight.as_ref().is_some_and(|w| w.value < 0.0);
        Ok(Reading {
            stable: flag(&f.stable),
            overload: flag(&f.overload),
            negative,
            zero: flag(&f.zero),
            net: flag(&f.net),
            weight,
            response: r.def.name.clone(),
            raw: bytes::show(frame),
        })
    }
}

fn group_rule(g: &GroupRule, text: &[u8]) -> bool {
    let v = if let Some(values) = &g.values {
        let t = bytes::to_text(text);
        values.contains(&t)
    } else if let Some(bit) = g.bit {
        text.first().is_some_and(|b| b & (1 << bit) != 0)
    } else {
        !text.is_empty()
    };
    v != g.inverted
}

/// `" 01.234"` → (1.234, 3); `"00012"` with 3 implied decimals → (0.012, 3); `"-0024"` → (-0.024, 3).
fn parse_number(text: &str, implied: u32) -> Option<(f64, u32)> {
    let t: String = text.chars().filter(|c| *c != ' ').collect();
    let (neg, digits) = match t.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, t.strip_prefix('+').unwrap_or(&t)),
    };
    if digits.is_empty()
        || !digits
            .chars()
            .all(|c| c.is_ascii_digit() || c == '.' || c == ',')
    {
        return None;
    }
    let digits = digits.replace(',', ".");
    if digits.matches('.').count() > 1 || !digits.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    let (value, decimals) = match digits.find('.') {
        Some(p) => (digits.parse::<f64>().ok()?, (digits.len() - p - 1) as u32),
        None => (
            digits.parse::<u64>().ok()? as f64 / 10f64.powi(implied as i32),
            implied,
        ),
    };
    let value = round(value, decimals);
    Some((if neg { -value } else { value }, decimals))
}

pub(crate) fn round(v: f64, decimals: u32) -> f64 {
    let p = 10f64.powi(decimals.min(9) as i32);
    (v * p).round() / p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers() {
        assert_eq!(parse_number(" 01.234", 0), Some((1.234, 3)));
        assert_eq!(parse_number("00012", 3), Some((0.012, 3)));
        assert_eq!(parse_number("-0024", 3), Some((-0.024, 3)));
        assert_eq!(parse_number("14,520", 0), Some((14.52, 3)));
        assert_eq!(parse_number("-----", 3), None);
        assert_eq!(parse_number("1.2.3", 0), None);
        assert_eq!(parse_number("", 0), None);
    }

    #[test]
    fn find_bytes() {
        assert_eq!(find(b"abc\r\n", b"\r\n"), Some(3));
        assert_eq!(find(b"ab", b"abc"), None);
    }
}
