//! How a simulated scale writes a reading.
//!
//! A template is driver text with placeholders between braces:
//!
//! | Placeholder | Writes |
//! |---|---|
//! | `{kg:06.3}`, `{g:05}`, `{lb:7.2}`, `{oz:5.1}` | The weight in that unit, without sign. After the colon: `0` pads with zeros (otherwise spaces), then the width, then `.` and the decimals. A leading `s` (`{g:s05}`) writes `-` for negative weights inside the width. |
//! | `{stable?S:U}` | `S` if the flag is true, `U` otherwise (either may be empty). Flags: `stable`, `motion`, `overload`, `negative`, `zero`, `net`. |
//! | `{xor:1}` | The XOR of the bytes written so far, from position 1 on. |
//! | `{bits:0x02,motion=7,overload=6}` | One byte: the base value, plus each listed bit set when its flag is true. |
//! | `{{`, `}}` | A literal brace. |

use crate::bytes;
use crate::driver::Unit;
use crate::sim::ScaleState;

#[derive(Debug, Clone, PartialEq)]
pub struct Template(Vec<Piece>);

#[derive(Debug, Clone, PartialEq)]
enum Piece {
    Lit(Vec<u8>),
    Num {
        unit: Unit,
        signed: bool,
        zero_pad: bool,
        width: usize,
        decimals: u32,
    },
    Cond {
        flag: Flag,
        then: Vec<u8>,
        otherwise: Vec<u8>,
    },
    Xor {
        from: usize,
    },
    Bits {
        base: u8,
        bits: Vec<(Flag, u8)>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Flag {
    Stable,
    Motion,
    Overload,
    Negative,
    Zero,
    Net,
}

impl Flag {
    fn parse(s: &str) -> Result<Flag, String> {
        Ok(match s {
            "stable" => Flag::Stable,
            "motion" => Flag::Motion,
            "overload" => Flag::Overload,
            "negative" => Flag::Negative,
            "zero" => Flag::Zero,
            "net" => Flag::Net,
            _ => return Err(format!("unknown flag `{s}`")),
        })
    }

    fn of(self, s: &ScaleState) -> bool {
        match self {
            Flag::Stable => s.stable,
            Flag::Motion => !s.stable,
            Flag::Overload => s.overload,
            Flag::Negative => s.weight_kg < 0.0,
            Flag::Zero => s.zero,
            Flag::Net => s.net,
        }
    }
}

impl Template {
    pub fn parse(text: &str) -> Result<Template, String> {
        let mut pieces = Vec::new();
        let mut lit = String::new();
        let mut chars = text.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '{' if chars.peek() == Some(&'{') => {
                    chars.next();
                    lit.push('{');
                }
                '}' if chars.peek() == Some(&'}') => {
                    chars.next();
                    lit.push('}');
                }
                '{' => {
                    let mut inner = String::new();
                    loop {
                        match chars.next() {
                            Some('}') => break,
                            Some(c) => inner.push(c),
                            None => return Err(format!("unclosed `{{` in {text:?}")),
                        }
                    }
                    if !lit.is_empty() {
                        pieces.push(Piece::Lit(bytes::from_text(&std::mem::take(&mut lit))?));
                    }
                    pieces.push(parse_placeholder(&inner)?);
                }
                '}' => return Err(format!("lone `}}` in {text:?}; write `}}}}`")),
                c => lit.push(c),
            }
        }
        if !lit.is_empty() {
            pieces.push(Piece::Lit(bytes::from_text(&lit)?));
        }
        Ok(Template(pieces))
    }

    pub fn render(&self, state: &ScaleState) -> Vec<u8> {
        let mut out = Vec::new();
        for p in &self.0 {
            match p {
                Piece::Lit(b) => out.extend_from_slice(b),
                Piece::Num {
                    unit,
                    signed,
                    zero_pad,
                    width,
                    decimals,
                } => {
                    let value = state.weight_kg / unit.to_kg();
                    let neg = value < 0.0 && *signed;
                    let digits = format!("{:.*}", *decimals as usize, value.abs());
                    let room = width.saturating_sub(neg as usize);
                    let s = match (zero_pad, neg) {
                        (true, true) => format!("-{digits:0>room$}"),
                        (true, false) => format!("{digits:0>room$}"),
                        (false, true) => format!("{:>width$}", format!("-{digits}")),
                        (false, false) => format!("{digits:>width$}"),
                    };
                    out.extend_from_slice(s.as_bytes());
                }
                Piece::Cond {
                    flag,
                    then,
                    otherwise,
                } => {
                    out.extend_from_slice(if flag.of(state) { then } else { otherwise });
                }
                Piece::Xor { from } => {
                    let x = out
                        .get(*from..)
                        .unwrap_or_default()
                        .iter()
                        .fold(0u8, |a, b| a ^ b);
                    out.push(x);
                }
                Piece::Bits { base, bits } => {
                    let b =
                        bits.iter().fold(
                            *base,
                            |acc, (f, bit)| if f.of(state) { acc | (1 << bit) } else { acc },
                        );
                    out.push(b);
                }
            }
        }
        out
    }
}

fn parse_placeholder(inner: &str) -> Result<Piece, String> {
    if let Some((flag, rest)) = inner.split_once('?') {
        let (then, otherwise) = rest.split_once(':').unwrap_or((rest, ""));
        return Ok(Piece::Cond {
            flag: Flag::parse(flag)?,
            then: bytes::from_text(then)?,
            otherwise: bytes::from_text(otherwise)?,
        });
    }
    let (name, spec) = inner.split_once(':').unwrap_or((inner, ""));
    match name {
        "kg" | "g" | "lb" | "oz" => {
            let unit = Unit::from_text(name).expect("known unit");
            let (signed, spec) = match spec.strip_prefix('s') {
                Some(rest) => (true, rest),
                None => (false, spec),
            };
            let zero_pad = spec.starts_with('0');
            let (w, d) = spec.split_once('.').unwrap_or((spec, "0"));
            let width = if w.is_empty() {
                0
            } else {
                w.parse()
                    .map_err(|_| format!("bad width in `{{{inner}}}`"))?
            };
            let decimals = d
                .parse()
                .map_err(|_| format!("bad decimals in `{{{inner}}}`"))?;
            Ok(Piece::Num {
                unit,
                signed,
                zero_pad,
                width,
                decimals,
            })
        }
        "xor" => Ok(Piece::Xor {
            from: if spec.is_empty() {
                0
            } else {
                spec.parse()
                    .map_err(|_| format!("bad position in `{{{inner}}}`"))?
            },
        }),
        "bits" => {
            let mut parts = spec.split(',');
            let base = parse_byte(parts.next().unwrap_or("0"))?;
            let bits = parts
                .map(|p| {
                    let (f, b) = p
                        .split_once('=')
                        .ok_or_else(|| format!("`{p}` should be flag=bit"))?;
                    let bit: u8 = b.trim().parse().map_err(|_| format!("bad bit in `{p}`"))?;
                    if bit > 7 {
                        return Err(format!("bit {bit} is past 7"));
                    }
                    Ok((Flag::parse(f.trim())?, bit))
                })
                .collect::<Result<Vec<_>, String>>()?;
            Ok(Piece::Bits { base, bits })
        }
        _ => Err(format!("unknown placeholder `{{{inner}}}`")),
    }
}

fn parse_byte(s: &str) -> Result<u8, String> {
    let s = s.trim();
    match s.strip_prefix("0x") {
        Some(h) => u8::from_str_radix(h, 16),
        None => s.parse(),
    }
    .map_err(|_| format!("bad byte `{s}`"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(kg: f64, stable: bool) -> ScaleState {
        ScaleState {
            weight_kg: kg,
            stable,
            ..ScaleState::default()
        }
    }

    #[test]
    fn numbers_and_conditions() {
        let t = Template::parse("\u{2}{g:05}{stable?e:i}\r").unwrap();
        assert_eq!(t.render(&state(1.0, true)), b"\x0201000e\r");
        let t = Template::parse("{g:s05}").unwrap();
        assert_eq!(t.render(&state(-0.024, true)), b"-0024");
        let t = Template::parse("{kg:6.3}").unwrap();
        assert_eq!(t.render(&state(0.119, true)), b" 0.119");
        assert_eq!(
            Template::parse("{kg:s6.3}")
                .unwrap()
                .render(&state(-0.119, true)),
            b"-0.119"
        );
    }

    #[test]
    fn xor_and_bits() {
        // Systel continuous: 01000eT
        let t = Template::parse("{g:05}{stable?e:i}{xor}").unwrap();
        assert_eq!(t.render(&state(1.0, true)), b"01000eT");
        assert_eq!(t.render(&state(1.056, false)), b"01056i[");
        let t = Template::parse("{bits:0x02,motion=7,zero=3}").unwrap();
        assert_eq!(t.render(&state(0.0, false)), vec![0x82]);
    }

    #[test]
    fn errors() {
        assert!(Template::parse("{nope}").is_err());
        assert!(Template::parse("{kg:06.3").is_err());
        assert!(Template::parse("a}b").is_err());
        assert_eq!(
            Template::parse("{{x}}")
                .unwrap()
                .render(&ScaleState::default()),
            b"{x}"
        );
    }
}
