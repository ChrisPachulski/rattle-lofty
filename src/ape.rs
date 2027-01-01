//! APE tags, and the formats that end in one: Monkey's Audio, WavPack and Musepack.
//!
//! lofty does not hand out the pictures of an APE tag as pictures, so neither does this.

use std::io::{Read, Seek, SeekFrom};

use crate::error::{Result, invalid};
use crate::id3::{self, Id3v2, parse_id3v2};
use crate::tag::{Tag, TagType};
use crate::text::utf8_decode_str;
use crate::util::{position, read_u8, read_u32_le, read_vec, stream_len};

#[derive(Debug, Clone, Copy)]
pub(crate) struct ApeHeader {
    pub(crate) size: u32,
    item_count: u32,
}

/// Reads what follows `APETAGEX`. A footer leaves the reader at the first item.
pub(crate) fn read_header<R: Read + Seek>(reader: &mut R, footer: bool) -> Result<ApeHeader> {
    let version = read_u32_le(reader)?;
    let mut size = read_u32_le(reader)?;
    if size < 32 {
        return invalid("APE tag has a bad size");
    }
    let item_count = read_u32_le(reader)?;
    if footer {
        reader.seek(SeekFrom::Current(-i64::from(size - 12)))?;
    } else {
        reader.seek(SeekFrom::Current(12))?;
    }
    // Version 1 has no header.
    if version == 2000 {
        size = size.saturating_add(32);
    }
    if u64::from(size) > stream_len(reader)? {
        return invalid("APE tag has a bad size");
    }
    Ok(ApeHeader { size, item_count })
}

/// Checks the items and skips the footer.
pub(crate) fn read_items<R: Read + Seek>(reader: &mut R, header: ApeHeader) -> Result<()> {
    let mut left = header.size;
    for _ in 0..header.item_count {
        if left < 11 {
            break;
        }
        let value_size = read_u32_le(reader)?;
        if value_size > left {
            return invalid("APE item has a bad size");
        }
        left -= 4;
        let flags = read_u32_le(reader)?;
        let mut key = Vec::new();
        loop {
            let byte = read_u8(reader)?;
            if byte == 0 {
                break;
            }
            key.push(byte);
        }
        let key = utf8_decode_str(key.as_slice())?;
        let value = read_vec(reader, value_size as usize)?;
        match (flags >> 1) & 3 {
            0 | 2 => {
                utf8_decode_str(value.as_slice())?;
            }
            1 => {}
            _ => return invalid("APE item has a bad type"),
        }
        let reserved = ["ID3", "TAG", "OGGS", "MP+"];
        if reserved.iter().any(|name| name.eq_ignore_ascii_case(key))
            || !(2..=255).contains(&key.len())
            || !key.bytes().all(|b| (0x20..=0x7e).contains(&b))
        {
            return invalid("APE item has a bad key");
        }
    }
    reader.seek(SeekFrom::Current(32))?;
    Ok(())
}

/// Reads the tag whose footer ends at the reader's position, if there is one.
pub(crate) fn read_tag_that_ends_here<R: Read + Seek>(reader: &mut R) -> Result<Option<ApeHeader>> {
    reader.seek(SeekFrom::Current(-32))?;
    let mut preamble = [0u8; 8];
    reader.read_exact(&mut preamble)?;
    if &preamble != b"APETAGEX" {
        return Ok(None);
    }
    let header = read_header(reader, true)?;
    read_items(reader, header)?;
    Ok(Some(header))
}

/// Refuses a tag that says it is larger than all that comes before its end.
pub(crate) fn check_start<R: Seek>(reader: &mut R, header: ApeHeader) -> Result<()> {
    if position(reader)? < u64::from(header.size) {
        return invalid("APE tag has a bad size");
    }
    Ok(())
}

/// The length of what is not a tag, which must not go below zero.
struct Left(u64);

impl Left {
    fn take(&mut self, size: u64) -> Result<()> {
        match self.0.checked_sub(size) {
            Some(rest) => {
                self.0 = rest;
                Ok(())
            }
            None => invalid("tag has a bad size"),
        }
    }
}

fn read_leading_id3v2<R: Read + Seek>(reader: &mut R, left: &mut Left) -> Result<Option<Id3v2>> {
    let Some((header, content)) = id3::find_id3v2(reader)? else {
        return Ok(None);
    };
    left.take(header.full_size())?;
    Ok(Some(parse_id3v2(&mut content.as_slice(), header)?))
}

struct Trailing {
    id3v1: bool,
    ape: Option<ApeHeader>,
}

fn read_trailing_tags<R: Read + Seek>(reader: &mut R, left: &mut Left) -> Result<Trailing> {
    let id3v1 = id3::find_id3v1(reader)?;
    if id3v1 {
        left.take(128)?;
    }
    left.take(u64::from(id3::skip_lyrics3v2(reader)?))?;
    let ape = read_tag_that_ends_here(reader)?;
    Ok(Trailing { id3v1, ape })
}

pub(crate) fn read_ape<R: Read + Seek>(reader: &mut R) -> Result<Vec<Tag>> {
    let mut left = Left(stream_len(reader)?);
    let id3v2 = read_leading_id3v2(reader, &mut left)?;
    let mut magic = [0u8; 4];
    reader.read_exact(&mut magic)?;
    match &magic {
        b"MAC " => {}
        b"APET" => {
            // lofty looks at the same four bytes again after each tag that it reads here, so it wants
            // tags until something is not one, and then gives up on the file.
            return invalid("APE tag at the start of the file");
        }
        _ => return invalid("no Monkey's Audio header"),
    }
    let trailing = read_trailing_tags(reader, &mut left)?;

    let mut tags = Vec::new();
    if trailing.id3v1 {
        tags.push(Tag::new(TagType::Id3v1));
    }
    if let Some(tag) = id3v2 {
        tags.push(tag.into_tag());
    }
    if trailing.ape.is_some() {
        tags.push(Tag::new(TagType::Ape));
    }
    Ok(tags)
}

pub(crate) fn read_wavpack<R: Read + Seek>(reader: &mut R) -> Result<Vec<Tag>> {
    let mut left = Left(stream_len(reader)?);
    let trailing = read_trailing_tags(reader, &mut left)?;
    let mut tags = Vec::new();
    if trailing.id3v1 {
        tags.push(Tag::new(TagType::Id3v1));
    }
    if trailing.ape.is_some() {
        tags.push(Tag::new(TagType::Ape));
    }
    Ok(tags)
}

pub(crate) fn read_musepack<R: Read + Seek>(reader: &mut R) -> Result<Vec<Tag>> {
    let mut left = Left(stream_len(reader)?);
    let id3v2 = read_leading_id3v2(reader, &mut left)?;
    let start = position(reader)?;
    let trailing = read_trailing_tags(reader, &mut left)?;
    if let Some(header) = trailing.ape {
        check_start(reader, header)?;
        left.take(u64::from(header.size))?;
    }
    reader.seek(SeekFrom::Start(start))?;
    let mut magic = [0u8; 4];
    reader.read_exact(&mut magic)?;

    let mut tags = Vec::new();
    if let Some(tag) = id3v2 {
        tags.push(tag.into_tag());
    }
    if trailing.id3v1 {
        tags.push(Tag::new(TagType::Id3v1));
    }
    if trailing.ape.is_some() {
        tags.push(Tag::new(TagType::Ape));
    }
    Ok(tags)
}
