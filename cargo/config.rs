// Written by twins.pl from src/config.rt: change that one.
//! Options for reading and writing.

/// What to read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParseOptions {
    pub(crate) read_properties: bool,
}

impl Default for ParseOptions {
    fn default() -> ParseOptions {
        ParseOptions::new()
    }
}

impl ParseOptions {
    pub const fn new() -> ParseOptions {
        ParseOptions { read_properties: true }
    }

    /// Whether to read the duration, the bitrates and the like. Some files are damaged only there.
    pub fn read_properties(&mut self, read_properties: bool) -> ParseOptions {
        self.read_properties = read_properties;
        *self
    }
}

/// How to write. Only lofty's defaults exist: ID3v2.4, and 1024 bytes of padding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WriteOptions {}

impl WriteOptions {
    pub const fn new() -> WriteOptions {
        WriteOptions {}
    }
}

/// How far past the start of a file its audio or its ID3v2 tag may be.
pub(crate) const MAX_JUNK_BYTES: u64 = 1024;
pub(crate) const PREFERRED_PADDING: u32 = 1024;
