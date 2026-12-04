use serde::{Serialize, ser::Serializer};

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("can't open {port}: {message}")]
    Open { port: String, message: String },
    #[error("no driver with id `{0}`")]
    UnknownDriver(String),
    #[error("{0} is not connected")]
    NotConnected(String),
    #[error("{0} is already connected")]
    AlreadyConnected(String),
    #[error(transparent)]
    Driver(#[from] weighing_scale_engine::DriverError),
    #[error(transparent)]
    Session(#[from] weighing_scale_engine::SessionError),
    #[error(transparent)]
    Catalog(#[from] weighing_scale_engine::catalog::CatalogError),
    #[error("can't download {url}: {message}")]
    Download { url: String, message: String },
    #[error("{0}")]
    Unsupported(String),
    #[error("{0}")]
    Other(String),
    #[cfg(mobile)]
    #[error(transparent)]
    PluginInvoke(#[from] tauri::plugin::mobile::PluginInvokeError),
}

impl Serialize for Error {
    fn serialize<S>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(self.to_string().as_ref())
    }
}
