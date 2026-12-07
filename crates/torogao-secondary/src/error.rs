use std::fmt;

#[derive(Debug, Clone)]
pub enum SecondaryError {
    Glb { detail: String },
    Plan { code: &'static str, detail: String },
    Refused { code: &'static str, detail: String },
    Io { detail: String },
}

impl SecondaryError {
    pub fn code(&self) -> &'static str {
        match self {
            SecondaryError::Glb { .. } => "TG-SEC-GLB",
            SecondaryError::Plan { code, .. } => code,
            SecondaryError::Refused { code, .. } => code,
            SecondaryError::Io { .. } => "TG-SEC-IO",
        }
    }
    pub fn detail(&self) -> &str {
        match self {
            SecondaryError::Glb { detail } => detail,
            SecondaryError::Plan { detail, .. } => detail,
            SecondaryError::Refused { detail, .. } => detail,
            SecondaryError::Io { detail } => detail,
        }
    }
}

impl fmt::Display for SecondaryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code(), self.detail())
    }
}
impl std::error::Error for SecondaryError {}

pub type Result<T> = std::result::Result<T, SecondaryError>;

pub fn io_err(e: std::io::Error) -> SecondaryError {
    SecondaryError::Io {
        detail: e.to_string(),
    }
}
