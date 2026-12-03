use serde::Serialize;

/// A driver that can't be used: bad JSON, bad definition, or made for a newer engine.
#[derive(Debug, thiserror::Error)]
pub enum DriverError {
    #[error("invalid driver JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error(
        "driver `{id}` needs engine {needed}; this engine is {have}. Update the plugin to use it"
    )]
    EngineTooOld { id: String, needed: u32, have: u32 },
    #[error("driver `{id}`: {msg}")]
    Invalid { id: String, msg: String },
}

impl DriverError {
    pub(crate) fn invalid(id: &str, msg: impl Into<String>) -> Self {
        Self::Invalid {
            id: id.to_string(),
            msg: msg.into(),
        }
    }
}

/// A frame the driver can't read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ParseError {
    #[error("frame not recognized: {frame}")]
    Unrecognized { frame: String },
    #[error("checksum mismatch in {frame}: computed {computed:#04x}, received {received:#04x}")]
    Checksum {
        frame: String,
        computed: u8,
        received: u8,
    },
    #[error("can't read the weight `{text}` in {frame}")]
    BadWeight { frame: String, text: String },
}

/// Talking to a scale failed.
#[derive(Debug, thiserror::Error)]
pub enum SessionError {
    #[error("the scale did not answer in time")]
    Timeout { last_error: Option<ParseError> },
    #[error("unexpected answer from the scale: {0}")]
    Unexpected(String),
    #[error(transparent)]
    Parse(#[from] ParseError),
    #[error("the driver has no `{0}` command")]
    NoCommand(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}
