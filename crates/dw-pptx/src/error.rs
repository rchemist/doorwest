//! One error type for the whole engine; the wasm boundary turns it into a JS exception message.
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(pub String);

pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

impl Error {
    pub fn new(s: impl Into<String>) -> Self {
        Error(s.into())
    }
}

/// `err!("fmt {}", x)` → `Err(Error)`.
#[macro_export]
macro_rules! err {
    ($($t:tt)*) => { Err($crate::error::Error::new(format!($($t)*))) };
}
