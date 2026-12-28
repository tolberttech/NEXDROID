use serde::Serialize;

/// Every failure carries a stable `kind`, a message, and (where we know one) a
/// concrete next step. The UI shows these verbatim: failures are never hidden.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    Conflict(String),
    #[error("{0}")]
    NotRunning(String),
    #[error("{message}")]
    Host { message: String, hint: String },
    #[error("The licence \"{id}\" must be accepted before this component can be installed")]
    LicenseRequired { id: String },
    #[error("Integrity check failed for {what}: expected {expected}, got {actual}")]
    Integrity { what: String, expected: String, actual: String },
    #[error("{command} failed: {detail}")]
    Command { command: String, detail: String },
    #[error("Timed out after {seconds}s waiting for {what}")]
    Timeout { what: String, seconds: u64 },
    #[error("Android reported: {0}")]
    Guest(String),
    #[error("Network error: {0}")]
    Network(#[from] reqwest::Error),
    #[error("Emulator control channel: {0}")]
    Rpc(String),
    #[error("Storage error: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("File error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Data format error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Archive error: {0}")]
    Zip(#[from] zip::result::ZipError),
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn kind(&self) -> &'static str {
        match self {
            Error::Invalid(_) => "invalid",
            Error::NotFound(_) => "not_found",
            Error::Conflict(_) => "conflict",
            Error::NotRunning(_) => "not_running",
            Error::Host { .. } => "host",
            Error::LicenseRequired { .. } => "license_required",
            Error::Integrity { .. } => "integrity",
            Error::Command { .. } => "command",
            Error::Timeout { .. } => "timeout",
            Error::Guest(_) => "guest",
            Error::Network(_) => "network",
            Error::Rpc(_) => "rpc",
            Error::Db(_) => "storage",
            Error::Io(_) => "io",
            Error::Json(_) => "format",
            Error::Zip(_) => "archive",
        }
    }

    pub fn hint(&self) -> Option<String> {
        match self {
            Error::Host { hint, .. } => Some(hint.clone()),
            Error::LicenseRequired { .. } => {
                Some("Read and accept the licence in Settings → Android components.".into())
            }
            Error::Integrity { .. } => {
                Some("The download was discarded. Try again; if it repeats, check for a proxy altering downloads.".into())
            }
            Error::NotRunning(_) => Some("Start the device first.".into()),
            _ => None,
        }
    }

    pub(crate) fn invalid(m: impl Into<String>) -> Self {
        Error::Invalid(m.into())
    }
}

impl From<tonic::Status> for Error {
    fn from(s: tonic::Status) -> Self {
        Error::Rpc(format!("{:?}: {}", s.code(), s.message()))
    }
}
impl From<tonic::transport::Error> for Error {
    fn from(e: tonic::transport::Error) -> Self {
        Error::Rpc(e.to_string())
    }
}

impl Serialize for Error {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut st = s.serialize_struct("Error", 3)?;
        st.serialize_field("kind", self.kind())?;
        st.serialize_field("message", &self.to_string())?;
        st.serialize_field("hint", &self.hint())?;
        st.end()
    }
}
