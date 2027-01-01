//! Reading numbers, and the limit on what a file can make the reader allocate.

use std::io::{self, Read, Seek, SeekFrom};

use crate::error::{Result, invalid};

/// lofty's default limit on one allocation whose size a file gives.
const ALLOCATION_LIMIT: usize = 16 * 1024 * 1024;

/// Reads `len` bytes, unless that is more than a file may ask for.
pub(crate) fn read_vec(reader: &mut dyn Read, len: usize) -> Result<Vec<u8>> {
    if len > ALLOCATION_LIMIT {
        return invalid("attempted allocation would exceed global limits");
    }
    let mut out = vec![0u8; len];
    reader.read_exact(out.as_mut_slice())?;
    Ok(out)
}

pub(crate) fn read_u8(reader: &mut dyn Read) -> io::Result<u8> {
    let mut buf = [0u8; 1];
    reader.read_exact(&mut buf)?;
    Ok(buf[0])
}

pub(crate) fn read_u16_be(reader: &mut dyn Read) -> io::Result<u16> {
    let mut buf = [0u8; 2];
    reader.read_exact(&mut buf)?;
    Ok(u16::from_be_bytes(buf))
}

pub(crate) fn read_u24_be(reader: &mut dyn Read) -> io::Result<u32> {
    let mut buf = [0u8; 4];
    reader.read_exact(&mut buf[1..])?;
    Ok(u32::from_be_bytes(buf))
}

pub(crate) fn read_u32_be(reader: &mut dyn Read) -> io::Result<u32> {
    let mut buf = [0u8; 4];
    reader.read_exact(&mut buf)?;
    Ok(u32::from_be_bytes(buf))
}

pub(crate) fn read_u64_be(reader: &mut dyn Read) -> io::Result<u64> {
    let mut buf = [0u8; 8];
    reader.read_exact(&mut buf)?;
    Ok(u64::from_be_bytes(buf))
}

pub(crate) fn position<R: Seek>(reader: &mut R) -> io::Result<u64> {
    reader.seek(SeekFrom::Current(0))
}

/// The length of the whole stream; its position stays.
pub(crate) fn stream_len<R: Seek>(reader: &mut R) -> io::Result<u64> {
    let current = position(reader)?;
    let len = reader.seek(SeekFrom::End(0))?;
    reader.seek(SeekFrom::Start(current))?;
    Ok(len)
}

/// Fills as much of `buf` as there is.
pub(crate) fn read_up_to<R: Read>(reader: &mut R, buf: &mut [u8]) -> io::Result<usize> {
    let mut filled = 0;
    while filled < buf.len() {
        let read = reader.read(&mut buf[filled..])?;
        if read == 0 {
            break;
        }
        filled += read;
    }
    Ok(filled)
}

/// Puts them in, for numbers of up to 28 bits.
pub(crate) fn synch(n: u32) -> Result<u32> {
    if n > 0x0fff_ffff {
        return invalid("integer too large to create a synchsafe representation");
    }
    Ok((n & 0x7f) | ((n & (0x7f << 7)) << 1) | ((n & (0x7f << 14)) << 2) | ((n & (0x7f << 21)) << 3))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::read::bytes::unsynch;

    #[test]
    fn synchsafe_numbers() {
        assert_eq!(synch(257).unwrap(), 0x201);
        assert_eq!(unsynch(0x201), 257);
        assert_eq!(unsynch(synch(0x0fff_ffff).unwrap()), 0x0fff_ffff);
        assert!(synch(0x1000_0000).is_err());
    }
}
