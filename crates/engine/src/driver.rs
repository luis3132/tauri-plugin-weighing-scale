//! A driver: how to talk to one kind of scale, written as data (`drivers/<id>.json`).

use regex::bytes::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};

use crate::bytes;
use crate::error::DriverError;
use crate::template::Template;

/// The engine version. A driver declares the version it needs (`engine`); a newer driver
/// is refused instead of being read wrong.
pub const ENGINE_VERSION: u32 = 1;

/// A driver as written in its JSON file.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DriverDef {
    #[serde(rename = "$schema", default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<String>,
    /// Stable, readable id. It is also the file name: `drivers/<id>.json`.
    pub id: String,
    /// Version of this driver. Raise it on every change.
    pub version: u32,
    /// Engine version this driver needs.
    pub engine: u32,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Scales known to speak this protocol.
    #[serde(default)]
    pub models: Vec<Model>,
    /// Where the protocol comes from (manual, technical note…).
    #[serde(default)]
    pub sources: Vec<String>,
    /// USB ids worth trying this driver on first. Only an ordering hint: most scales use a
    /// generic USB-serial chip that says nothing about the scale.
    #[serde(default)]
    pub usb: Vec<UsbHint>,
    pub connection: Connection,
    /// Unit of the weight when a response doesn't say it.
    #[serde(default = "default_unit")]
    pub unit: Unit,
    pub reading: ReadingMode,
    pub framing: Framing,
    pub responses: Vec<ResponseDef>,
    #[serde(default)]
    pub commands: Commands,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identify: Option<Identify>,
    /// Example frames with the reading they must give. Checked by the tests and the CI.
    #[serde(default)]
    pub samples: Vec<Sample>,
    /// How a simulated scale answers with this driver.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub simulation: Option<Simulation>,
}

fn default_unit() -> Unit {
    Unit::Kg
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Model {
    pub brand: String,
    pub model: String,
    /// Someone tested this model with the scale in hand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verified: Option<Verification>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Verification {
    pub by: String,
    /// `YYYY-MM-DD`
    pub date: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UsbHint {
    /// Vendor id, hex (`"1A86"`).
    pub vid: String,
    /// Product id, hex. Missing: any product of the vendor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Connection {
    pub baud_rate: u32,
    pub data_bits: u8,
    pub parity: Parity,
    pub stop_bits: u8,
    #[serde(default)]
    pub flow_control: FlowControl,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Parity {
    None,
    Even,
    Odd,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FlowControl {
    #[default]
    None,
    Software,
    Hardware,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Unit {
    Kg,
    G,
    Lb,
    Oz,
}

impl Unit {
    pub fn to_kg(self) -> f64 {
        match self {
            Unit::Kg => 1.0,
            Unit::G => 0.001,
            Unit::Lb => 0.453_592_37,
            Unit::Oz => 0.028_349_523_125,
        }
    }

    pub fn from_text(text: &str) -> Option<Unit> {
        match text.trim().to_ascii_lowercase().as_str() {
            "kg" => Some(Unit::Kg),
            "g" | "gr" => Some(Unit::G),
            "lb" | "lbs" => Some(Unit::Lb),
            "oz" => Some(Unit::Oz),
            _ => None,
        }
    }
}

/// How readings are obtained.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "lowercase", deny_unknown_fields)]
pub enum ReadingMode {
    /// Ask for every reading: run `steps`, then wait for a response.
    Poll {
        steps: Vec<Step>,
        /// Pause between two readings.
        #[serde(default = "default_interval")]
        interval_ms: u64,
        /// How long to wait for the response.
        #[serde(default = "default_timeout")]
        timeout_ms: u64,
    },
    /// The scale sends readings on its own.
    Continuous {
        /// Without a frame for this long, the scale is considered silent.
        #[serde(default = "default_timeout")]
        timeout_ms: u64,
    },
}

fn default_interval() -> u64 {
    200
}
fn default_timeout() -> u64 {
    1000
}

/// One step of a conversation. Exactly one of `send`, `expect` or `wait_ms`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    /// Bytes to send.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub send: Option<String>,
    /// Regular expression the answer must match (for example `"\\x06"` for an ACK).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expect: Option<String>,
    /// How long to wait for `expect`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
    /// Pause.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait_ms: Option<u64>,
}

/// How a response is cut out of the incoming bytes: by its end (and optionally its start),
/// or by a fixed length.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Framing {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<String>,
    /// Any of these ends a frame (the end is part of the frame).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub end: Vec<String>,
    /// Frames of fixed length. Without `start`, a frame that doesn't read resynchronises one byte at a time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length: Option<usize>,
    /// Bytes kept while waiting for an end; past this, the oldest are dropped.
    #[serde(default = "default_max_length")]
    pub max_length: usize,
}

fn default_max_length() -> usize {
    128
}

/// One kind of response. The first whose pattern matches the whole frame is used.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResponseDef {
    pub name: String,
    /// Regular expression over bytes (Unicode off) with named groups. It must match the whole frame.
    pub pattern: String,
    /// Where the weight is. Missing: a status-only response.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weight: Option<WeightDef>,
    #[serde(default)]
    pub flags: FlagRules,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checksum: Option<ChecksumDef>,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WeightDef {
    #[serde(default = "default_weight_group")]
    pub group: String,
    /// Decimals implied when the number has no decimal point (`00012` with 3 → 0.012).
    #[serde(default)]
    pub decimals: u32,
    /// Group holding the sign (`-` makes it negative).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sign_group: Option<String>,
    /// Group holding the unit (`kg`, `g`, `lb`, `oz`). Missing: the driver's `unit`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit_group: Option<String>,
}

fn default_weight_group() -> String {
    "weight".into()
}

/// How each flag is read from a response. A missing rule means `false`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FlagRules {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stable: Option<Rule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overload: Option<Rule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub negative: Option<Rule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zero: Option<Rule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub net: Option<Rule>,
}

/// A flag rule: a constant, or read from a group.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Rule {
    Const(bool),
    Group(GroupRule),
}

/// Read from a group: its text is one of `in`; or bit `bit` of its first byte is set;
/// or, with neither, the group matched something. `inverted` flips the result.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroupRule {
    pub group: String,
    #[serde(rename = "in", default, skip_serializing_if = "Option::is_none")]
    pub values: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bit: Option<u8>,
    #[serde(default)]
    pub inverted: bool,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChecksumDef {
    #[serde(rename = "type")]
    pub kind: ChecksumKind,
    /// Group whose bytes are checked.
    pub over: String,
    /// Group holding the received checksum byte.
    pub value: String,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChecksumKind {
    /// XOR of the bytes.
    Xor,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Commands {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tare: Vec<Step>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub zero: Vec<Step>,
}

/// How to recognise the scale: run `steps` (sends and expects); then, if `reading`,
/// a valid reading must come.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Identify {
    #[serde(default)]
    pub steps: Vec<Step>,
    #[serde(default = "yes")]
    pub reading: bool,
}

fn yes() -> bool {
    true
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sample {
    /// The frame, as driver text.
    pub frame: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub expect: Expected,
}

/// What a sample must give. Missing fields aren't checked.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Expected {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weight_kg: Option<f64>,
    /// The response carries no weight (a status).
    #[serde(default)]
    pub no_weight: bool,
    /// The frame must fail: `"unrecognized"`, `"checksum"` or `"badWeight"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub response: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stable: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overload: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub negative: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zero: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub net: Option<bool>,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Simulation {
    /// Maximum weight.
    pub capacity_kg: f64,
    /// Display divisions, from the smallest weights up. The last has no `up_to_kg`.
    pub divisions: Vec<Division>,
    /// For continuous scales: how often a frame is sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interval_ms: Option<u64>,
    /// What the scale answers to what it receives.
    #[serde(default)]
    pub replies: Vec<Reply>,
    /// How a reading is written. The first whose `when` fits the scale state is used;
    /// if none fits, nothing is sent (some scales stay silent while the weight moves).
    pub responses: Vec<SimResponse>,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Division {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub up_to_kg: Option<f64>,
    pub step_kg: f64,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reply {
    /// When the received bytes end with this…
    pub on: String,
    /// …send this (literal)…
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub send: Option<String>,
    /// …and then, if true, a reading.
    #[serde(default)]
    pub reading: bool,
    /// What the command does to the simulated scale.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<SimAction>,
}

/// A command the simulated scale carries out.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SimAction {
    Tare,
    Zero,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SimResponse {
    #[serde(default)]
    pub when: When,
    /// See [`crate::template`].
    pub template: String,
    /// `false` when this answer carries nothing the driver reads (a lone NAK, for example).
    #[serde(default = "yes")]
    pub readable: bool,
}

/// Conditions on the scale state. Missing: any value.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct When {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stable: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overload: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub negative: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zero: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub net: Option<bool>,
}

// ---------------------------------------------------------------------------------------
// Compiled driver
// ---------------------------------------------------------------------------------------

/// A driver checked and ready to use: regular expressions compiled, byte strings decoded.
#[derive(Debug, Clone)]
pub struct Driver {
    pub def: DriverDef,
    pub(crate) start: Option<Vec<u8>>,
    pub(crate) ends: Vec<Vec<u8>>,
    pub(crate) responses: Vec<CompiledResponse>,
    pub(crate) sim_responses: Vec<(When, Template, bool)>,
}

#[derive(Debug, Clone)]
pub(crate) struct CompiledResponse {
    pub def: ResponseDef,
    pub regex: Regex,
}

/// A conversation step with its bytes decoded and its regex compiled.
#[derive(Debug, Clone)]
pub enum CompiledStep {
    Send(Vec<u8>),
    Expect { regex: Regex, timeout_ms: u64 },
    Wait(u64),
}

pub(crate) fn byte_regex(pattern: &str) -> Result<Regex, regex::Error> {
    RegexBuilder::new(pattern).unicode(false).build()
}

impl Driver {
    /// Reads and checks a driver from its JSON.
    pub fn from_json(json: &str) -> Result<Driver, DriverError> {
        Driver::from_value(serde_json::from_str(json)?)
    }

    /// Reads and checks a driver from parsed JSON. A driver made for a newer engine is refused
    /// as such, before its fields are read (a newer driver may have fields this engine doesn't know).
    pub fn from_value(value: serde_json::Value) -> Result<Driver, DriverError> {
        if let Some(needed) = value.get("engine").and_then(|v| v.as_u64())
            && needed > u64::from(ENGINE_VERSION)
        {
            let id = value
                .get("id")
                .and_then(|v| v.as_str())
                .unwrap_or("?")
                .to_string();
            return Err(DriverError::EngineTooOld {
                id,
                needed: needed as u32,
                have: ENGINE_VERSION,
            });
        }
        Driver::compile(serde_json::from_value(value)?)
    }

    pub fn compile(def: DriverDef) -> Result<Driver, DriverError> {
        let id = def.id.clone();
        let bad = |msg: String| DriverError::invalid(&id, msg);

        if def.engine > ENGINE_VERSION {
            return Err(DriverError::EngineTooOld {
                id,
                needed: def.engine,
                have: ENGINE_VERSION,
            });
        }
        if def.id.is_empty()
            || !def
                .id
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        {
            return Err(bad(
                "the id must be lowercase letters, digits and dashes".into()
            ));
        }
        let c = &def.connection;
        if !(5..=8).contains(&c.data_bits) {
            return Err(bad("data_bits must be 5 to 8".into()));
        }
        if !(1..=2).contains(&c.stop_bits) {
            return Err(bad("stop_bits must be 1 or 2".into()));
        }

        let f = &def.framing;
        if f.end.is_empty() == f.length.is_none() {
            return Err(bad("framing needs either `end` or `length`".into()));
        }
        let start = f
            .start
            .as_deref()
            .map(|s| bytes::from_text_in(&id, "framing.start", s))
            .transpose()?;
        let ends = f
            .end
            .iter()
            .map(|e| bytes::from_text_in(&id, "framing.end", e))
            .collect::<Result<Vec<_>, _>>()?;
        if ends.iter().any(Vec::is_empty) || start.as_ref().is_some_and(Vec::is_empty) {
            return Err(bad("framing start and ends can't be empty".into()));
        }

        if def.responses.is_empty() {
            return Err(bad("there must be at least one response".into()));
        }
        let mut responses = Vec::with_capacity(def.responses.len());
        for r in &def.responses {
            let regex =
                byte_regex(&r.pattern).map_err(|e| bad(format!("response `{}`: {e}", r.name)))?;
            let names: Vec<&str> = regex.capture_names().flatten().collect();
            let mut need: Vec<&str> = Vec::new();
            if let Some(w) = &r.weight {
                need.push(&w.group);
                need.extend(w.sign_group.as_deref());
                need.extend(w.unit_group.as_deref());
            }
            for rule in [
                &r.flags.stable,
                &r.flags.overload,
                &r.flags.negative,
                &r.flags.zero,
                &r.flags.net,
            ]
            .into_iter()
            .flatten()
            {
                if let Rule::Group(g) = rule {
                    need.push(&g.group);
                    if g.bit.is_some_and(|b| b > 7) {
                        return Err(bad(format!("response `{}`: bit must be 0 to 7", r.name)));
                    }
                }
            }
            if let Some(ck) = &r.checksum {
                need.push(&ck.over);
                need.push(&ck.value);
            }
            if let Some(missing) = need.iter().find(|n| !names.contains(n)) {
                return Err(bad(format!(
                    "response `{}` uses group `{missing}`, which its pattern doesn't have",
                    r.name
                )));
            }
            responses.push(CompiledResponse {
                def: r.clone(),
                regex,
            });
        }

        let mut steps: Vec<(&str, &Vec<Step>)> = vec![
            ("commands.tare", &def.commands.tare),
            ("commands.zero", &def.commands.zero),
        ];
        if let ReadingMode::Poll { steps: s, .. } = &def.reading {
            if s.is_empty() {
                return Err(bad("a poll reading needs at least one step".into()));
            }
            steps.push(("reading.steps", s));
        }
        if let Some(i) = &def.identify {
            steps.push(("identify.steps", &i.steps));
        }
        for (what, list) in steps {
            for s in list {
                compile_step(&id, what, s)?;
            }
        }

        let mut sim_responses = Vec::new();
        if let Some(sim) = &def.simulation {
            if sim.divisions.is_empty() || sim.divisions.iter().any(|d| d.step_kg <= 0.0) {
                return Err(bad(
                    "simulation.divisions needs at least one positive step".into()
                ));
            }
            for r in &sim.replies {
                bytes::from_text_in(&id, "simulation.replies.on", &r.on)?;
                if let Some(s) = &r.send {
                    bytes::from_text_in(&id, "simulation.replies.send", s)?;
                }
            }
            for r in &sim.responses {
                let t = Template::parse(&r.template)
                    .map_err(|e| bad(format!("simulation template: {e}")))?;
                sim_responses.push((r.when, t, r.readable));
            }
        }

        Ok(Driver {
            start,
            ends,
            responses,
            sim_responses,
            def,
        })
    }

    pub fn id(&self) -> &str {
        &self.def.id
    }

    pub fn steps(&self, steps: &[Step]) -> Vec<CompiledStep> {
        // Already validated in `compile`.
        steps
            .iter()
            .map(|s| compile_step(&self.def.id, "", s).expect("validated"))
            .collect()
    }
}

fn compile_step(id: &str, what: &str, s: &Step) -> Result<CompiledStep, DriverError> {
    let set = s.send.is_some() as u8 + s.expect.is_some() as u8 + s.wait_ms.is_some() as u8;
    if set != 1 {
        return Err(DriverError::invalid(
            id,
            format!("{what}: each step has exactly one of send, expect or wait_ms"),
        ));
    }
    if let Some(send) = &s.send {
        return Ok(CompiledStep::Send(bytes::from_text_in(id, what, send)?));
    }
    if let Some(expect) = &s.expect {
        let regex =
            byte_regex(expect).map_err(|e| DriverError::invalid(id, format!("{what}: {e}")))?;
        return Ok(CompiledStep::Expect {
            regex,
            timeout_ms: s.timeout_ms.unwrap_or(500),
        });
    }
    Ok(CompiledStep::Wait(s.wait_ms.unwrap_or(0)))
}
