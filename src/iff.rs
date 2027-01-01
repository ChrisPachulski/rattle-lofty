//! WAV and AIFF, which are chunks.

use std::io::{Read, Seek, SeekFrom};

use crate::error::{Result, invalid};
use crate::id3::{Header, Id3v2, parse_id3v2};
use crate::tag::{Tag, TagType};
use crate::text::utf8_decode_str;
use crate::util::{read_u8, read_u16_be, read_u32_be, read_u32_le, read_vec, stream_len};

/// Printable ASCII with spaces only at the end.
fn is_valid_fourcc(fourcc: &[u8; 4]) -> bool {
    let mut has_spaces = false;
    for byte in fourcc {
        if *byte == b' ' {
            has_spaces = true;
        } else if has_spaces || !byte.is_ascii_graphic() {
            return false;
        }
    }
    true
}

struct Chunks<'a, R> {
    reader: &'a mut R,
    big_endian: bool,
    total: u64,
    remaining: u64,
    chunk_size: u32,
    chunk_remaining: u32,
}

impl<R: Read + Seek> Chunks<'_, R> {
    fn position(&self) -> u64 {
        self.total - self.remaining
    }

    /// Goes to the next chunk and gives its name.
    fn next(&mut self) -> Result<Option<[u8; 4]>> {
        self.skip()?;
        if self.remaining < 8 {
            return Ok(None);
        }
        let mut fourcc = [0u8; 4];
        self.reader.read_exact(&mut fourcc)?;
        if !is_valid_fourcc(&fourcc) {
            self.remaining = 0;
            return Ok(None);
        }
        let size =
            if self.big_endian { read_u32_be(self.reader)? } else { read_u32_le(self.reader)? };
        if u64::from(size) > self.remaining {
            self.remaining = 0;
            return Ok(None);
        }
        self.remaining -= 8;
        self.chunk_size = size;
        self.chunk_remaining = size;
        Ok(Some(fourcc))
    }

    /// Goes past the rest of the chunk.
    fn skip(&mut self) -> Result<()> {
        if self.chunk_remaining > 0 {
            self.reader.seek(SeekFrom::Current(i64::from(self.chunk_remaining)))?;
            self.remaining = self.remaining.saturating_sub(u64::from(self.chunk_remaining));
            self.chunk_remaining = 0;
        }
        self.skip_padding(self.chunk_size)?;
        self.chunk_size = 0;
        Ok(())
    }

    /// A chunk of odd size has a byte of padding, unless its writer forgot.
    fn skip_padding(&mut self, chunk_size: u32) -> Result<()> {
        if chunk_size % 2 == 0 || self.remaining < 1 {
            return Ok(());
        }
        let padding = read_u8(self.reader)?;
        let mut size = 1;
        if padding != 0 && self.remaining > 4 {
            let mut next = [padding, 0, 0, 0];
            self.reader.read_exact(&mut next[1..])?;
            if is_valid_fourcc(&next) {
                self.reader.seek(SeekFrom::Current(-4))?;
                size = 0;
            } else {
                self.reader.seek(SeekFrom::Current(-3))?;
            }
        }
        self.remaining = self.remaining.saturating_sub(size);
        Ok(())
    }

    /// Reads bytes of the chunk.
    fn read(&mut self, len: u32) -> Result<Vec<u8>> {
        if len > self.chunk_remaining {
            return invalid("chunk is too small");
        }
        let out = read_vec(self.reader, len as usize)?;
        self.remaining = self.remaining.saturating_sub(u64::from(len));
        self.chunk_remaining -= len;
        Ok(out)
    }

    fn read_all(&mut self) -> Result<Vec<u8>> {
        // A chunk that was read from is asked for whole again only by mistake; none is here.
        self.read(self.chunk_size)
    }

    /// Reads an ID3v2 chunk into `found`.
    fn read_id3v2(&mut self, found: &mut Option<Id3v2>) -> Result<()> {
        let content = self.read_all()?;
        if content.len() < 10 {
            return Ok(());
        }
        let mut reader = content.as_slice();
        let header = Header::parse(&mut reader)?;
        let tag = parse_id3v2(&mut reader, header)?;
        match found {
            Some(first) => first.append(tag),
            None => *found = Some(tag),
        }
        Ok(())
    }

    /// Reads the items of a RIFF INFO list that fills the rest of this chunk; gives their number.
    fn read_riff_info(&mut self) -> Result<usize> {
        let outer_remaining = self.remaining.saturating_sub(u64::from(self.chunk_remaining));
        let outer_size = self.chunk_size;
        self.remaining = u64::from(self.chunk_remaining);
        self.chunk_size = 0;
        self.chunk_remaining = 0;

        let mut items = 0;
        while self.next()?.is_some() {
            // An item that is not UTF-8 is dropped.
            if utf8_decode_str(self.read_all()?.as_slice()).is_ok() {
                items += 1;
            }
        }

        self.skip()?;
        if self.remaining > 0 {
            self.reader.seek(SeekFrom::Current(self.remaining as i64))?;
        }
        self.remaining = outer_remaining;
        self.chunk_size = 0;
        self.chunk_remaining = 0;
        self.skip_padding(outer_size)?;
        Ok(items)
    }
}

/// Checks the first 12 bytes and gives the chunks after them.
fn open<'a, R: Read + Seek>(
    reader: &'a mut R,
    big_endian: bool,
    forms: &[&[u8; 4]],
) -> Result<Chunks<'a, R>> {
    let mut head = [0u8; 12];
    reader.read_exact(&mut head)?;
    let magic: &[u8] = if big_endian { b"FORM" } else { b"RIFF" };
    if &head[..4] != magic || !forms.iter().any(|form| &head[8..] == form.as_slice()) {
        return invalid("unknown file type");
    }
    let total = stream_len(reader)?.saturating_sub(12);
    Ok(Chunks { reader, big_endian, total, remaining: total, chunk_size: 0, chunk_remaining: 0 })
}

pub(crate) fn read_wav<R: Read + Seek>(reader: &mut R) -> Result<Vec<Tag>> {
    let mut chunks = open(reader, false, &[b"WAVE"])?;
    let mut id3v2: Option<Id3v2> = None;
    let mut items = 0;
    while let Some(fourcc) = chunks.next()? {
        match &fourcc {
            b"LIST" => {
                if chunks.chunk_size < 4 {
                    return invalid("LIST chunk is too small");
                }
                let kind = chunks.read(4)?;
                if kind.as_slice() != b"INFO" {
                    continue;
                }
                if chunks.position() + u64::from(chunks.chunk_remaining) > chunks.total {
                    return invalid("LIST chunk has a bad size");
                }
                items += chunks.read_riff_info()?;
            }
            b"ID3 " | b"id3 " => chunks.read_id3v2(&mut id3v2)?,
            _ => {}
        }
    }
    let mut tags = Vec::new();
    if items > 0 {
        tags.push(Tag::new(TagType::RiffInfo));
    }
    if let Some(tag) = id3v2 {
        tags.push(tag.into_tag());
    }
    Ok(tags)
}

pub(crate) fn read_aiff<R: Read + Seek>(reader: &mut R) -> Result<Vec<Tag>> {
    let mut chunks = open(reader, true, &[b"AIFF", b"AIFC"])?;
    let mut id3v2: Option<Id3v2> = None;
    let mut has_text = false;
    let mut seen: Vec<[u8; 4]> = Vec::new();
    let mut comments = 0;
    while let Some(fourcc) = chunks.next()? {
        match &fourcc {
            b"ID3 " | b"id3 " => chunks.read_id3v2(&mut id3v2)?,
            b"ANNO" => {
                utf8_decode_str(chunks.read_all()?.as_slice())?;
                has_text = true;
            }
            b"COMT" if comments == 0 && chunks.chunk_size >= 2 => {
                read_aiff_comments(&mut chunks, &mut comments)?;
            }
            b"NAME" | b"AUTH" | b"(c) " if !seen.contains(&fourcc) => {
                utf8_decode_str(chunks.read_all()?.as_slice())?;
                seen.push(fourcc);
                has_text = true;
            }
            _ => {}
        }
    }
    let mut tags = Vec::new();
    if has_text || comments > 0 {
        tags.push(Tag::new(TagType::AiffText));
    }
    if let Some(tag) = id3v2 {
        tags.push(tag.into_tag());
    }
    Ok(tags)
}

fn read_aiff_comments<R: Read + Seek>(
    chunks: &mut Chunks<'_, R>,
    comments: &mut usize,
) -> Result<()> {
    let count = read_u16_be(&mut chunks.read(2)?.as_slice())?;
    for i in 0..count {
        // A timestamp, a marker and the size of the text.
        let head = chunks.read(8)?;
        let size = u16::from_be_bytes([head[6], head[7]]);
        utf8_decode_str(chunks.read(u32::from(size))?.as_slice())?;
        if size % 2 != 0 && i + 1 < count && chunks.read(1)?[0] != 0 {
            return Ok(());
        }
        *comments += 1;
    }
    Ok(())
}
