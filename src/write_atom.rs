//! The headers of MP4 atoms, for writing.

use std::io::{Read, Seek, SeekFrom};

use crate::error::{Result, invalid};
use crate::read::text::utf8_decode;
use crate::util::{position, read_u32_be, read_u64_be, read_vec};

#[derive(Debug, Clone, Copy)]
pub(crate) struct Atom {
    pub(crate) start: u64,
    /// With the header.
    pub(crate) len: u64,
    pub(crate) extended: bool,
    /// `----` if the atom is a freeform one, whose names were then read.
    pub(crate) name: [u8; 4],
}

impl Atom {
    pub(crate) fn header_len(&self) -> u64 {
        if self.extended { 16 } else { 8 }
    }

    pub(crate) fn data_start(&self) -> u64 {
        self.start + self.header_len()
    }

    pub(crate) fn data_len(&self) -> u64 {
        self.len - self.header_len()
    }

    /// Reads a header. `None` means that nothing after this can be read.
    pub(crate) fn read<R: Read + Seek>(reader: &mut R, left: u64) -> Result<Option<Atom>> {
        let Some(atom) = Atom::read_header(reader, left)? else {
            return Ok(None);
        };
        if &atom.name == b"----" {
            // Wrapping, as lofty's release build does when a long header is all that is left.
            if left.wrapping_sub(atom.header_len()) < 8 {
                return invalid("freeform atom is too small");
            }
            let mut left = atom.len - 8;
            if left < 24 {
                return invalid("freeform atom is too small");
            }
            read_freeform_name(reader, b"mean", &mut left)?;
            read_freeform_name(reader, b"name", &mut left)?;
        }
        Ok(Some(atom))
    }

    fn read_header<R: Read + Seek>(reader: &mut R, left: u64) -> Result<Option<Atom>> {
        let start = position(reader)?;
        let len = u64::from(read_u32_be(reader)?);
        let mut name = [0u8; 4];
        reader.read_exact(&mut name)?;
        if !name.iter().all(|b| (0x20..=0x7e).contains(b) || *b == 0xa9) {
            reader.seek(SeekFrom::End(0))?;
            return Ok(None);
        }
        let (len, extended) = match len {
            // To the end of the file. lofty does not count the header here.
            0 => {
                let pos = position(reader)?;
                let end = reader.seek(SeekFrom::End(0))?;
                reader.seek(SeekFrom::Start(pos))?;
                (end.wrapping_sub(pos), false)
            }
            1 => (read_u64_be(reader)?, true),
            _ => (len, false),
        };
        let atom = Atom { start, len, extended, name };
        if len < atom.header_len() {
            reader.seek(SeekFrom::End(0))?;
            return invalid("atom is too small");
        }
        if atom.data_len() > left {
            if &name == b"free" {
                reader.seek(SeekFrom::End(0))?;
                return Ok(None);
            }
            return invalid("atom has a bad size");
        }
        Ok(Some(atom))
    }

    /// Goes from the end of the header to the end of the atom.
    pub(crate) fn skip<R: Read + Seek>(&self, reader: &mut R) -> Result<()> {
        if !self.extended {
            // lofty's own truncation; only an atom of more than 4 GiB that says it is 0 long has it.
            reader.seek(SeekFrom::Current(i64::from(self.len as u32) - 8))?;
            return Ok(());
        }
        let Some(end) = position(reader)?.checked_add(self.len - 16) else {
            return invalid("atom is too large");
        };
        reader.seek(SeekFrom::Start(end))?;
        Ok(())
    }
}

fn read_freeform_name<R: Read + Seek>(
    reader: &mut R,
    name: &[u8; 4],
    left: &mut u64,
) -> Result<()> {
    let Some(atom) = Atom::read_header(reader, *left)? else {
        return invalid("freeform atom has no name");
    };
    if atom.name != *name || atom.len < 12 || atom.len > *left {
        return invalid("freeform atom has a bad name");
    }
    reader.seek(SeekFrom::Current(4))?;
    let content = read_vec(reader, (atom.len - 12) as usize)?;
    *left -= atom.len;
    utf8_decode(content.as_slice())?;
    Ok(())
}

/// Whether a `meta` atom has a version and flags. Goes past them.
pub(crate) fn meta_is_full<R: Read + Seek>(reader: &mut R) -> Result<bool> {
    read_u32_be(reader)?;
    let mut name = [0u8; 4];
    reader.read_exact(&mut name)?;
    if matches!(&name, b"hdlr" | b"ilst" | b"mhdr" | b"ctry" | b"lang") {
        reader.seek(SeekFrom::Current(-8))?;
        Ok(false)
    } else {
        reader.seek(SeekFrom::Current(-4))?;
        Ok(true)
    }
}
