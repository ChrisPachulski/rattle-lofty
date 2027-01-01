// Written by twins.pl from src/error.rt: change that one.
//! Why something could not be read or written.

use std::fmt;
use std::io;

/// Why a file could not be read or a tag not be written.
///
/// lofty has a family of error types here. Most callers only ask whether there was one, so
/// this keeps the reason as text and nothing else.
#[derive(Debug)]
pub enum LoftyError {
    Io(io::Error),
    Invalid(&'static str),
}

impl fmt::Display for LoftyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoftyError::Io(e) => write!(f, "{}", e),
            LoftyError::Invalid(what) => f.write_str(what),
        }
    }
}

impl std::error::Error for LoftyError {}

impl From<io::Error> for LoftyError {
    fn from(e: io::Error) -> LoftyError {
        LoftyError::Io(e)
    }
}

pub type Result<T> = std::result::Result<T, LoftyError>;

pub(crate) fn invalid<T>(what: &'static str) -> Result<T> {
    Err(LoftyError::Invalid(what))
}
