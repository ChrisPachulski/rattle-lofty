// Written by twins.pl from src/read/stream.rt: change that one.
//! Reading a file's bytes, with no way to panic and an end to every loop.
//!
//! What is read here comes from a file that may be damaged or hostile. So nothing adds or indexes without a
//! check, and a loop that waits for the data to end also counts its turns.

use crate::error::{Result, invalid};
use crate::read::bytes::{part, rest};

/// lofty's default limit on one allocation whose size a file gives.
const ALLOCATION_LIMIT: usize = 16 * 1024 * 1024;
const WINDOW: usize = 8 * 1024;

/// Where a file's bytes come from.
pub trait Source {
    /// Puts the bytes from `at` on in `out` and gives their number, which is less than asked for only at the end
    /// of the file, or if it can't be read.
    fn read_at(&mut self, at: u64, out: &mut [u8]) -> usize;

    /// All bytes, if they are in memory already. If not, this is empty.
    fn loaded(&self) -> &[u8];

    /// What these bytes of zlib's format hold, up to the first error, and whether there was none.
    fn inflate(&mut self, data: &[u8]) -> (Vec<u8>, bool);
}

/// A file and a place in it, which may be past its end.
pub struct Input<S: Source> {
    source: S,
    len: u64,
    at: u64,
    /// Bytes of the file from `window_at` on, `window_len` of them.
    window: Vec<u8>,
    window_at: u64,
    window_len: usize,
}

impl<S: Source> Input<S> {
    pub fn new(source: S, len: u64) -> Input<S> {
        Input { source, len, at: 0, window: Vec::new(), window_at: 0, window_len: 0 }
    }

    pub fn source(&mut self) -> &mut S {
        &mut self.source
    }

    pub fn len(&self) -> u64 {
        self.len
    }

    pub fn position(&self) -> u64 {
        self.at
    }

    pub fn seek(&mut self, at: u64) {
        self.at = at;
    }

    pub fn skip(&mut self, count: u64) {
        self.at = self.at.saturating_add(count);
    }

    pub fn back(&mut self, count: u64) {
        self.at = self.at.saturating_sub(count);
    }
}

impl<S: Source> Input<S> {
    /// The bytes here that need no reading.
    fn at_hand(&self) -> &[u8] {
        let loaded = self.source.loaded();
        if !loaded.is_empty() {
            return rest(loaded, self.at.min(1 << 62) as usize);
        }
        if self.at < self.window_at {
            return &[];
        }
        let window = part(self.window.as_slice(), 0, self.window_len);
        rest(window, (self.at - self.window_at).min(1 << 62) as usize)
    }

    /// Puts some bytes in `out` and gives their number, which is 0 only at the end or if `out` is empty.
    fn pull(&mut self, out: &mut [u8]) -> usize {
        if self.at >= self.len || out.len() == 0 {
            return 0;
        }
        let count = copy(self.at_hand(), out);
        if count > 0 {
            self.at = self.at.saturating_add(count as u64);
            return count;
        }
        if out.len() >= WINDOW {
            let count = self.source.read_at(self.at, out).min(out.len());
            self.at = self.at.saturating_add(count as u64);
            return count;
        }
        if self.window.is_empty() {
            self.window = vec![0u8; WINDOW];
        }
        self.window_len = self.source.read_at(self.at, self.window.as_mut_slice());
        self.window_at = self.at;
        let count = copy(self.at_hand(), out);
        self.at = self.at.saturating_add(count as u64);
        count
    }
}

/// Copies as much as there is and fits, and gives how much that was.
pub fn copy(from: &[u8], to: &mut [u8]) -> usize {
    let count = from.len().min(to.len());
    to[..count].copy_from_slice(&from[..count]);
    count
}

/// Fills as much of `out` as there is, and gives how much that was.
pub fn read_up_to<S: Source>(from: &mut Input<S>, out: &mut [u8]) -> usize {
    let len = out.len();
    let mut filled = 0;
    for _ in 0..len {
        if filled >= len {
            break;
        }
        let count = from.pull(&mut out[filled..]);
        if count == 0 {
            break;
        }
        filled = filled.saturating_add(count);
    }
    filled.min(len)
}

pub fn read_exact<S: Source>(from: &mut Input<S>, out: &mut [u8]) -> Result<()> {
    if read_up_to(from, out) < out.len() {
        return invalid("failed to fill whole buffer");
    }
    Ok(())
}

/// Reads `len` bytes, unless that is more than a file may ask for.
pub fn read_vec<S: Source>(from: &mut Input<S>, len: usize) -> Result<Vec<u8>> {
    if len > ALLOCATION_LIMIT {
        return invalid("attempted allocation would exceed global limits");
    }
    let mut out = vec![0u8; len];
    read_exact(from, out.as_mut_slice())?;
    Ok(out)
}

pub fn read_u8<S: Source>(from: &mut Input<S>) -> Result<u8> {
    if let &[byte] = part(from.at_hand(), 0, 1) {
        from.skip(1);
        return Ok(byte);
    }
    let mut bytes = [0u8; 1];
    read_exact(from, bytes.as_mut_slice())?;
    Ok(bytes[0])
}

pub fn read_u16_be<S: Source>(from: &mut Input<S>) -> Result<u16> {
    let mut bytes = [0u8; 2];
    read_exact(from, bytes.as_mut_slice())?;
    Ok(u16::from_be_bytes(bytes))
}

pub fn read_four<S: Source>(from: &mut Input<S>) -> Result<[u8; 4]> {
    if let &[a, b, c, d] = part(from.at_hand(), 0, 4) {
        from.skip(4);
        return Ok([a, b, c, d]);
    }
    let mut bytes = [0u8; 4];
    read_exact(from, bytes.as_mut_slice())?;
    Ok(bytes)
}

pub fn read_u32_be<S: Source>(from: &mut Input<S>) -> Result<u32> {
    Ok(u32::from_be_bytes(read_four(from)?))
}

pub fn read_u32_le<S: Source>(from: &mut Input<S>) -> Result<u32> {
    Ok(u32::from_le_bytes(read_four(from)?))
}

/// Reads `count` bytes, or what there is if that is less.
pub fn read_available<S: Source>(input: &mut Input<S>, count: u64) -> Vec<u8> {
    let (at, len) = (input.position(), input.len());
    let there = if at < len { len - at } else { 0 };
    let mut out = vec![0u8; there.min(count).min(1 << 40) as usize];
    let read = read_up_to(input, out.as_mut_slice());
    out.truncate(read);
    out
}

/// Bytes that were read already, as a file of their own.
pub struct Memory<'a> {
    pub data: &'a [u8],
}

impl Source for Memory<'_> {
    fn read_at(&mut self, at: u64, out: &mut [u8]) -> usize {
        if at >= self.data.len() as u64 {
            return 0;
        }
        copy(self.data.get(at as usize..).unwrap_or(&[]), out)
    }

    fn loaded(&self) -> &[u8] {
        self.data
    }

    /// Nothing that is read from memory is compressed.
    fn inflate(&mut self, _data: &[u8]) -> (Vec<u8>, bool) {
        (Vec::new(), false)
    }
}
