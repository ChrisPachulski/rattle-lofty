//! FLAC metadata blocks.

use std::io::{Read, Seek, SeekFrom};

use crate::error::{Result, invalid};
use crate::id3::{self, parse_id3v2};
use crate::ogg::read_comments;
use crate::picture::Picture;
use crate::tag::{Tag, TagType};
use crate::util::{read_u8, read_u24_be, read_vec};

pub(crate) const STREAMINFO: u8 = 0;
pub(crate) const PADDING: u8 = 1;
pub(crate) const VORBIS_COMMENT: u8 = 4;
pub(crate) const PICTURE: u8 = 6;

pub(crate) struct Block {
    pub(crate) kind: u8,
    pub(crate) last: bool,
    /// Without the block's header.
    size: u32,
    /// Empty if the content was not wanted.
    pub(crate) content: Vec<u8>,
}

impl Block {
    /// Reads a block, but skips the content of those that have no pictures.
    fn read<R: Read + Seek>(reader: &mut R) -> Result<Block> {
        let mut block = Block::read_header(reader)?;
        if block.kind == VORBIS_COMMENT || block.kind == PICTURE {
            block.content = read_vec(reader, block.size as usize)?;
        } else {
            reader.seek(SeekFrom::Current(i64::from(block.size)))?;
        }
        Ok(block)
    }

    pub(crate) fn read_all<R: Read>(reader: &mut R) -> Result<Block> {
        let mut block = Block::read_header(reader)?;
        block.content = read_vec(reader, block.size as usize)?;
        Ok(block)
    }

    fn read_header<R: Read>(reader: &mut R) -> Result<Block> {
        let head = read_u8(reader)?;
        let size = read_u24_be(reader)?;
        Ok(Block { kind: head & 0x7f, last: head & 0x80 != 0, size, content: Vec::new() })
    }
}

/// Reads the marker and the block that has to come first.
fn read_stream_info<R: Read + Seek>(reader: &mut R) -> Result<Block> {
    let mut marker = [0u8; 4];
    reader.read_exact(&mut marker)?;
    if &marker != b"fLaC" {
        return invalid("file missing \"fLaC\" stream marker");
    }
    let block = Block::read_all(reader)?;
    if block.kind != STREAMINFO {
        return invalid("file missing mandatory STREAMINFO block");
    }
    Ok(block)
}

pub(crate) fn read<R: Read + Seek>(reader: &mut R) -> Result<Vec<Tag>> {
    let mut tags = Vec::new();
    if let Some((header, content)) = id3::find_id3v2(reader)? {
        tags.push(parse_id3v2(&mut content.as_slice(), header)?.into_tag());
    }
    let info = read_stream_info(reader)?;
    if info.size < 14 {
        return invalid("STREAMINFO block is too small");
    }

    // The last comment block counts; the picture blocks come after its own pictures.
    let mut comments: Option<Vec<Picture>> = None;
    let mut pictures = Vec::new();
    let mut last = info.last;
    while !last {
        let block = Block::read(reader)?;
        last = block.last;
        if block.content.is_empty() {
            continue;
        }
        if block.kind == VORBIS_COMMENT {
            comments = Some(read_comments(block.content.as_slice())?);
        } else if let Ok(picture) = Picture::from_flac_bytes(block.content.as_slice()) {
            pictures.push(picture);
        }
    }
    if comments.is_some() || !pictures.is_empty() {
        let mut all = comments.unwrap_or_default();
        all.append(&mut pictures);
        tags.push(Tag::with_pictures(TagType::VorbisComments, all));
    }
    Ok(tags)
}
