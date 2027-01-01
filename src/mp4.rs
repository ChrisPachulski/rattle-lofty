//! MP4 atoms, down to the pictures of `moov.udta.meta.ilst`.

use std::io::{self, Cursor, Read, Seek, SeekFrom};

use crate::error::{Result, invalid};
use crate::picture::{MimeType, Picture, PictureType};
use crate::tag::{Tag, TagType};
use crate::text::utf8_decode_str;
use crate::util::{position, read_u32_be, read_u64_be, read_vec, stream_len};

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
    utf8_decode_str(content.as_slice())?;
    Ok(())
}

/// A reader that keeps count of what is left of the atom it is in.
///
/// Its arithmetic is lofty's, whose results decide what is read of a file with wrong sizes.
struct AtomReader<R> {
    reader: R,
    start: u64,
    left: u64,
    len: u64,
}

impl<R: Read + Seek> AtomReader<R> {
    fn new(mut reader: R) -> Result<AtomReader<R>> {
        let len = stream_len(&mut reader)?;
        Ok(AtomReader { reader, start: 0, left: len, len })
    }

    fn enter(&mut self, atom: Atom) {
        self.start = atom.data_start();
        self.left = atom.data_len();
        self.len = atom.data_len();
    }

    fn next(&mut self) -> Result<Option<Atom>> {
        if self.left == 0 {
            return Ok(None);
        }
        if self.left < 8 {
            return invalid("atom has a bad size");
        }
        let left = self.left;
        Atom::read(self, left)
    }
}

impl<R: Read + Seek> Read for AtomReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.left == 0 {
            return Ok(0);
        }
        let read = self.reader.read(buf)?;
        self.left = self.left.saturating_sub(read as u64);
        Ok(read)
    }
}

impl<R: Read + Seek> Seek for AtomReader<R> {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        match pos {
            SeekFrom::Start(at) => {
                if at > self.len {
                    self.left = 0;
                    return self.reader.seek(SeekFrom::Start(self.start + self.len));
                }
                let at = self.reader.seek(SeekFrom::Start(self.start + at))?;
                self.left = self.len.saturating_sub(at);
                Ok(at)
            }
            SeekFrom::End(back) => {
                let end = self.start + self.len;
                if back >= 0 {
                    self.left = 0;
                    return self.reader.seek(SeekFrom::Start(end));
                }
                let back = self.len.min(back.unsigned_abs());
                self.reader.seek(SeekFrom::Start(end.saturating_sub(back)))
            }
            SeekFrom::Current(by) => {
                self.left = if by < 0 {
                    self.left.saturating_add(by.unsigned_abs())
                } else {
                    self.left.saturating_sub(by as u64)
                };
                self.reader.seek(SeekFrom::Current(by))
            }
        }
    }
}

/// The `covr` atoms of an `ilst`, each with its pictures.
type Covers = Vec<Vec<Picture>>;

pub(crate) fn read<R: Read + Seek>(reader: &mut R) -> Result<Vec<Tag>> {
    let mut reader = AtomReader::new(reader)?;
    check_file_type(&mut reader)?;
    let moov = find_moov(&mut reader)?;
    reader.enter(moov);

    let mut covers: Option<Covers> = None;
    while let Ok(Some(atom)) = reader.next() {
        if &atom.name != b"udta" {
            atom.skip(&mut reader)?;
            continue;
        }
        let Some(found) = read_udta(&mut reader, atom.data_len())? else {
            continue;
        };
        match &mut covers {
            None => covers = Some(found),
            // The pictures of a second tag join the first tag's first cover.
            Some(first) => {
                for picture in found.into_iter().flatten() {
                    if first.is_empty() {
                        first.push(Vec::new());
                    }
                    first[0].push(picture);
                }
            }
        }
    }
    Ok(match covers {
        Some(covers) => {
            let pictures = covers.into_iter().flatten().collect();
            vec![Tag::with_pictures(TagType::Mp4Ilst, pictures)]
        }
        None => Vec::new(),
    })
}

fn check_file_type<R: Read + Seek>(reader: &mut AtomReader<R>) -> Result<()> {
    let Some(atom) = reader.next()? else {
        return invalid("unknown file type");
    };
    if &atom.name != b"ftyp" || atom.len < 12 {
        return invalid("unknown file type");
    }
    let mut brand = [0u8; 4];
    reader.read_exact(&mut brand)?;
    reader.seek(SeekFrom::Current((atom.len - 12) as i64))?;
    utf8_decode_str(&brand)?;
    Ok(())
}

fn find_moov<R: Read + Seek>(reader: &mut AtomReader<R>) -> Result<Atom> {
    while let Ok(Some(atom)) = reader.next() {
        if &atom.name == b"moov" {
            return Ok(atom);
        }
        atom.skip(reader)?;
    }
    invalid("file has no moov atom")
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

/// Finds an atom among those in the next `len` bytes, of which `read` are taken to be read.
fn find_in<R: Read + Seek>(
    reader: &mut AtomReader<R>,
    name: &[u8; 4],
    mut read: u64,
    len: u64,
) -> Result<Option<Atom>> {
    while read < len {
        let Some(atom) = reader.next()? else {
            break;
        };
        if atom.name == *name {
            return Ok(Some(atom));
        }
        read += atom.len;
        atom.skip(reader)?;
    }
    Ok(None)
}

fn read_udta<R: Read + Seek>(reader: &mut AtomReader<R>, len: u64) -> Result<Option<Covers>> {
    let Some(meta) = find_in(reader, b"meta", 8, len)? else {
        return Ok(None);
    };
    let read = if meta_is_full(reader)? { 12 } else { 8 };
    let Some(ilst) = find_in(reader, b"ilst", read, meta.len)? else {
        return Ok(None);
    };
    let content = read_vec(reader, ilst.data_len() as usize)?;
    Ok(Some(read_ilst(content)?))
}

fn read_ilst(content: Vec<u8>) -> Result<Covers> {
    let mut reader = AtomReader::new(Cursor::new(content))?;
    let mut covers = Vec::new();
    while let Ok(Some(atom)) = reader.next() {
        match &atom.name {
            b"free" | b"skip" => atom.skip(&mut reader)?,
            b"covr" => {
                if let Some(cover) = read_cover(&mut reader, &atom)? {
                    covers.push(cover);
                }
            }
            // The value of any other atom can only be dropped; its sizes can be wrong, though.
            _ => {
                read_data(&mut reader, &atom)?;
            }
        }
    }
    Ok(covers)
}

fn read_cover<R: Read + Seek>(
    reader: &mut AtomReader<R>,
    atom: &Atom,
) -> Result<Option<Vec<Picture>>> {
    let mut pictures = Vec::new();
    for (data_type, data) in read_data(reader, atom)? {
        let mime_type = match data_type {
            0 => None,
            12 => Some(MimeType::Gif),
            13 => Some(MimeType::Jpeg),
            14 => Some(MimeType::Png),
            27 => Some(MimeType::Bmp),
            _ => return Ok(None),
        };
        pictures.push(Picture {
            pic_type: PictureType::Other,
            mime_type,
            description: None,
            data,
        });
    }
    Ok(if pictures.is_empty() { None } else { Some(pictures) })
}

/// The types and contents of the `data` atoms in an atom.
fn read_data<R: Read + Seek>(
    reader: &mut AtomReader<R>,
    atom: &Atom,
) -> Result<Vec<(u32, Vec<u8>)>> {
    let mut out = Vec::new();
    let Some(to_read) = (atom.start + atom.len).checked_sub(position(reader)?) else {
        // lofty panics here. This is an error instead.
        return invalid("atom has a bad size");
    };
    let mut pos = 0;
    while pos < to_read {
        let Some(next) = reader.next()? else {
            break;
        };
        if next.len < 16 {
            break;
        }
        if &next.name != b"data" {
            pos += next.len;
            next.skip(reader)?;
            continue;
        }
        // These two go past the count of what is left, as lofty's do.
        let mut type_set = [0u8; 1];
        reader.left = reader.left.saturating_sub(1);
        reader.reader.read_exact(&mut type_set)?;
        if type_set[0] != 0 {
            let rest = next.len - 9;
            reader.seek(SeekFrom::Current(rest as i64))?;
            pos += rest;
            continue;
        }
        let mut data_type = [0u8; 4];
        reader.left = reader.left.saturating_sub(3);
        reader.reader.read_exact(&mut data_type[1..])?;
        // The locale.
        reader.seek(SeekFrom::Current(4))?;
        let len = (next.len - 16) as usize;
        if len > 0 {
            out.push((u32::from_be_bytes(data_type), read_vec(reader, len)?));
        }
        pos += next.len;
    }
    Ok(out)
}
