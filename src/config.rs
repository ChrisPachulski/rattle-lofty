//! Options for reading and writing.

/// What to read. Properties are never read here, so asking for them changes nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ParseOptions {}

impl ParseOptions {
    pub const fn new() -> ParseOptions {
        ParseOptions {}
    }

    pub fn read_properties(&mut self, _read_properties: bool) -> ParseOptions {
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
