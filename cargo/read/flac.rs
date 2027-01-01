// Written by twins.pl from src/read/flac.rt: change that one.
//! FLAC metadata blocks.

use std::time::Duration;

use crate::config::ParseOptions;
use crate::error::{Result, invalid};
use crate::picture::Picture;
use crate::properties::FileProperties;
use crate::read::bytes::{bitrate, same, u32_be};
use crate::read::comments::read_comments;
use crate::read::id3;
use crate::read::stream::{Input, Source, read_exact, read_u32_be, read_vec};
use crate::tag::Tag;

const STREAMINFO: u8 = 0;
const VORBIS_COMMENT: u8 = 4;
const PICTURE: u8 = 6;

struct Block {
    kind: u8,
    last: bool,
    /// Empty if nothing here needs it.
    content: Vec<u8>,
}

impl Block {
    fn read<S: Source>(input: &mut Input<S>, is_first: bool) -> Result<Block> {
        let head = read_u32_be(input)?;
        let (kind, size) = ((head >> 24) as u8 & 0x7f, head & 0xff_ffff);
        let content = if is_first || kind == VORBIS_COMMENT || kind == PICTURE {
            read_vec(input, size as usize)?
        } else {
            input.skip(size as u64);
            Vec::new()
        };
        Ok(Block { kind, last: head >> 31 == 1, content })
    }
}

pub fn read_properties(info: &[u8], stream: u64, file: u64) -> Option<FileProperties> {
    if info.len() < 34 {
        return None;
    }
    let bits = u32_be(info, 10)?;
    let sample_rate = bits >> 12;
    let samples = ((bits & 0xf) as u64) << 32 | u32_be(info, 14)? as u64;
    let mut millis = 0;
    if sample_rate > 0 {
        millis = samples.wrapping_mul(1000) / sample_rate as u64;
    }
    Some(FileProperties {
        duration: Duration::from_millis(millis),
        overall_bitrate: Some(if stream > 0 { bitrate(file, millis) } else { 0 }),
        audio_bitrate: Some(bitrate(stream, millis)),
        sample_rate: Some(sample_rate),
        bit_depth: Some((bits >> 4 & 0b1_1111) as u8 + 1),
        channels: Some((bits >> 9 & 7) as u8 + 1),
        channel_mask: None,
    })
}

pub fn read<S: Source>(input: &mut Input<S>, options: ParseOptions) -> Result<(Vec<Tag>, FileProperties)> {
    let mut tags = Vec::new();
    if let Some(tag) = id3::read_first(input)? {
        tags.push(tag);
    }
    let mut marker = [0u8; 4];
    read_exact(input, marker.as_mut_slice())?;
    if !same(marker.as_slice(), b"fLaC") {
        return invalid("file missing \"fLaC\" stream marker");
    }
    let info = Block::read(input, true)?;
    if info.kind != STREAMINFO {
        return invalid("file missing mandatory STREAMINFO block");
    }
    if info.content.len() < 14 {
        return invalid("STREAMINFO block is too small");
    }

    // The last comment block counts; the picture blocks come after its own pictures.
    let mut comments: Option<Tag> = None;
    let mut pictures = Vec::new();
    let mut last = info.last;
    // Each block has four bytes of its own.
    for _ in 0..input.len() {
        if last {
            break;
        }
        let block = Block::read(input, false)?;
        last = block.last;
        if block.content.is_empty() {
            continue;
        }
        if block.kind == VORBIS_COMMENT {
            comments = Some(read_comments(block.content.as_slice())?);
        } else if block.kind == PICTURE
            && let Ok(picture) = Picture::from_flac_bytes(block.content.as_slice())
        {
            pictures.push(picture);
        }
    }
    if comments.is_some() || !pictures.is_empty() {
        let mut tag = comments.unwrap_or(Tag::new(crate::tag::TagType::VorbisComments));
        for picture in pictures {
            tag.push_picture(picture);
        }
        tags.push(tag);
    }

    let mut properties = FileProperties::unknown();
    if options.read_properties {
        let (at, len) = (input.position(), input.len());
        if at > len {
            return invalid("file is too short");
        }
        match read_properties(info.content.as_slice(), len - at, len) {
            Some(read) => properties = read,
            None => return invalid("failed to fill whole buffer"),
        }
    }
    Ok((tags, properties))
}
