// Written by twins.pl from src/read/ape.rt: change that one.
//! APE tags, and Monkey's Audio.
//!
//! lofty does not hand out the pictures of an APE tag as pictures, so neither does this.

use std::time::Duration;

use crate::config::ParseOptions;
use crate::error::{Result, invalid};
use crate::properties::FileProperties;
use crate::read::bytes::{byte, part, rest, same, same_letters, u16_le, u32_le};
use crate::read::id3;
use crate::read::stream::{Input, Source, read_exact, read_u8, read_u32_le, read_vec};
use crate::read::text::{pieces, text_of, utf8_decode, utf8_from};
use crate::tag::{ItemKey, ItemValue, Tag, TagItem, TagType};

#[derive(Clone, Copy)]
pub struct ApeHeader {
    pub size: u32,
    item_count: u32,
}

/// Reads what follows `APETAGEX`. A footer leaves the input at the first item.
pub fn read_header<S: Source>(input: &mut Input<S>, footer: bool) -> Result<ApeHeader> {
    let version = read_u32_le(input)?;
    let mut size = read_u32_le(input)?;
    if size < 32 {
        return invalid("APE tag has a bad size");
    }
    let item_count = read_u32_le(input)?;
    if footer {
        let count = size as u64 - 12;
        if input.position() < count {
            return invalid("APE tag has a bad size");
        }
        input.back(count);
    } else {
        input.skip(12);
    }
    // Version 1 has no header.
    if version == 2000 {
        size = size.saturating_add(32);
    }
    if size as u64 > input.len() {
        return invalid("APE tag has a bad size");
    }
    Ok(ApeHeader { size, item_count })
}

fn is_valid_key(key: &[u8]) -> bool {
    if key.len() < 2 || key.len() > 255 {
        return false;
    }
    for name in ["ID3", "TAG", "OGGS", "MP+"] {
        if same_letters(name.as_bytes(), key) {
            return false;
        }
    }
    for &byte in key {
        if byte < 0x20 || byte > 0x7e {
            return false;
        }
    }
    true
}

/// Reads a key up to its null. No key that is longer than 255 bytes is valid.
fn read_key<S: Source>(input: &mut Input<S>) -> Result<String> {
    let mut key = Vec::new();
    for _ in 0..1024 {
        let byte = read_u8(input)?;
        if byte == 0 {
            return utf8_decode(key.as_slice());
        }
        key.push(byte);
    }
    invalid("APE item has a bad key")
}

/// Adds a number that may have the total after a slash.
fn add_pair(tag: &mut Tag, text: &[u8], number_key: ItemKey, total_key: ItemKey) {
    for at in 0..text.len() {
        if text[at] == b'/' {
            tag.push_text(number_key, text_of(part(text, 0, at)));
            tag.push_text(total_key, text_of(rest(text, at + 1)));
            return;
        }
    }
    tag.push_text(number_key, text_of(text));
}

fn add_item(tag: &mut Tag, key: ItemKey, value: ItemValue) {
    match value {
        ItemValue::Text(text) => match key {
            ItemKey::TrackNumber | ItemKey::TrackTotal => {
                add_pair(tag, text.as_bytes(), ItemKey::TrackNumber, ItemKey::TrackTotal);
            }
            ItemKey::DiscNumber | ItemKey::DiscTotal => {
                add_pair(tag, text.as_bytes(), ItemKey::DiscNumber, ItemKey::DiscTotal);
            }
            _ => {
                for text in pieces(text.as_bytes(), 0) {
                    tag.push_text(key, text);
                }
            }
        },
        other => tag.push_item(TagItem::new(key, other)),
    }
}

/// Reads the items and skips the footer.
pub fn read_items<S: Source>(input: &mut Input<S>, header: ApeHeader) -> Result<Tag> {
    let mut left = header.size;
    let mut items: Vec<(String, ItemValue)> = Vec::new();
    for _ in 0..header.item_count {
        if left < 11 {
            break;
        }
        let value_size = read_u32_le(input)?;
        if value_size > left {
            return invalid("APE item has a bad size");
        }
        left -= 4;
        let flags = read_u32_le(input)?;
        let key = read_key(input)?;
        let value = read_vec(input, value_size as usize)?;
        let value = match flags >> 1 & 3 {
            0 => ItemValue::Text(utf8_from(value)?),
            1 => ItemValue::Binary(value),
            2 => ItemValue::Locator(utf8_from(value)?),
            _ => return invalid("APE item has a bad type"),
        };
        if !is_valid_key(key.as_bytes()) {
            return invalid("APE item has a bad key");
        }
        // An item takes the place of an earlier one with its key.
        for at in 0..items.len() {
            if at < items.len() && same_letters(items[at].0.as_bytes(), key.as_bytes()) {
                items.remove(at);
                break;
            }
        }
        items.push((key, value));
    }
    input.skip(32);
    let mut tag = Tag::new(TagType::Ape);
    for (key, value) in items {
        if let Some(key) = ItemKey::from_key(TagType::Ape, key.as_str()) {
            add_item(&mut tag, key, value);
        }
    }
    Ok(tag)
}

/// Reads the tag whose footer ends here, if there is one. If not, this leaves the input 24 bytes back.
pub fn read_tag_that_ends_here<S: Source>(input: &mut Input<S>) -> Result<Option<(ApeHeader, Tag)>> {
    if input.position() < 32 {
        return invalid("file is too short");
    }
    input.back(32);
    let mut preamble = [0u8; 8];
    read_exact(input, preamble.as_mut_slice())?;
    if !same(preamble.as_slice(), b"APETAGEX") {
        return Ok(None);
    }
    let header = read_header(input, true)?;
    let tag = read_items(input, header)?;
    Ok(Some((header, tag)))
}

/// The tags at the end of a file.
pub struct Trailing {
    pub id3v1: Option<Tag>,
    pub ape: Option<Tag>,
    /// The size of the APE tag.
    pub ape_size: u64,
}

/// Reads the tags at the end of the file, and takes the ID3v1 tag's size from `left`.
pub fn read_trailing<S: Source>(input: &mut Input<S>, left: &mut u64) -> Result<Trailing> {
    let id3v1 = id3::find_id3v1(input)?;
    if id3v1.is_some() {
        take(left, 128)?;
    }
    id3::check_lyrics3v2(input)?;
    let mut trailing = Trailing { id3v1, ape: None, ape_size: 0 };
    if let Some((header, tag)) = read_tag_that_ends_here(input)? {
        trailing.ape = Some(tag);
        trailing.ape_size = header.size as u64;
    }
    Ok(trailing)
}

/// Takes the size of a tag from the length of what is not one, which must not go below zero.
pub fn take(left: &mut u64, size: u64) -> Result<()> {
    if size > *left {
        return invalid("tag has a bad size");
    }
    *left -= size;
    Ok(())
}

/// Reads the ID3v2 tag at the start.
pub fn read_leading<S: Source>(input: &mut Input<S>, left: &mut u64) -> Result<Option<Tag>> {
    match id3::find_id3v2(input)? {
        Some((header, tag)) => {
            take(left, header.full_size())?;
            Ok(Some(tag.into_tag()))
        }
        None => Ok(None),
    }
}

/// The header of a Monkey's Audio file.
struct Sound {
    blocks_per_frame: u32,
    final_frame_blocks: u32,
    frame_count: u32,
    bit_depth: u8,
    channels: u8,
    sample_rate: u32,
}

fn read_sound<S: Source>(input: &mut Input<S>) -> Result<Sound> {
    let mut bytes = [0u8; 2];
    read_exact(input, bytes.as_mut_slice())?;
    let version = u16::from_le_bytes(bytes);
    if version >= 3980 {
        let descriptor = read_vec(input, 46)?;
        let descriptor_len = u32_le(descriptor.as_slice(), 2).unwrap_or(0);
        input.skip(descriptor_len.saturating_sub(52) as u64);
        let header = read_vec(input, 24)?;
        let header = header.as_slice();
        return Ok(Sound {
            blocks_per_frame: u32_le(header, 4).unwrap_or(0),
            final_frame_blocks: u32_le(header, 8).unwrap_or(0),
            frame_count: u32_le(header, 12).unwrap_or(0),
            bit_depth: byte(header, 16),
            channels: byte(header, 18),
            sample_rate: u32_le(header, 20).unwrap_or(0),
        });
    }
    let header = read_vec(input, 26)?;
    let header = header.as_slice();
    let (level, flags) = (u16_le(header, 0), u16_le(header, 2));
    Ok(Sound {
        blocks_per_frame: if version >= 3950 {
            73728 * 4
        } else if version >= 3900 || version >= 3800 && level >= 4000 {
            73728
        } else {
            9216
        },
        final_frame_blocks: u32_le(header, 22).unwrap_or(0),
        frame_count: u32_le(header, 18).unwrap_or(0),
        bit_depth: if flags & 1 != 0 {
            8
        } else if flags & 8 != 0 {
            24
        } else {
            16
        },
        channels: byte(header, 4),
        sample_rate: u32_le(header, 6).unwrap_or(0),
    })
}

/// Kilobits per second, from bytes and milliseconds.
pub fn rate(bytes: u64, millis: f64) -> u32 {
    (bytes as f64 * 8.0 / millis + 0.5) as u32
}

fn sound_properties(sound: &Sound, stream: u64, file: u64) -> FileProperties {
    let mut properties = FileProperties::unknown();
    properties.bit_depth = Some(sound.bit_depth);
    properties.channels = Some(sound.channels);
    properties.sample_rate = Some(sound.sample_rate);
    properties.overall_bitrate = Some(0);
    properties.audio_bitrate = Some(0);
    let is_valid = sound.channels >= 1 && sound.channels <= 32 && sound.frame_count > 0;
    if !is_valid || sound.sample_rate == 0 {
        return properties;
    }
    let mut samples = sound.final_frame_blocks as u64;
    if samples > 1 {
        samples = samples.wrapping_add((sound.blocks_per_frame as u64).wrapping_mul(sound.frame_count as u64 - 1));
    }
    let millis = samples as f64 * 1000.0 / sound.sample_rate as f64;
    properties.duration = Duration::from_millis((millis + 0.5) as u64);
    properties.audio_bitrate = Some(rate(stream, millis));
    properties.overall_bitrate = Some(rate(file, millis));
    properties
}

pub fn read<S: Source>(input: &mut Input<S>, options: ParseOptions) -> Result<(Vec<Tag>, FileProperties)> {
    let mut left = input.len().saturating_sub(input.position());
    let id3v2 = read_leading(input, &mut left)?;
    let mut magic = [0u8; 4];
    read_exact(input, magic.as_mut_slice())?;
    if same(magic.as_slice(), b"APET") {
        // lofty looks at the same four bytes again after each tag that it reads here, so it wants tags until
        // something is not one, and then gives up on the file.
        return invalid("APE tag at the start of the file");
    }
    if !same(magic.as_slice(), b"MAC ") {
        return invalid("no Monkey's Audio header");
    }
    let start = input.position();
    let trailing = read_trailing(input, &mut left)?;
    let file = input.position();

    let mut tags = Vec::new();
    if let Some(tag) = trailing.id3v1 {
        tags.push(tag);
    }
    if let Some(tag) = id3v2 {
        tags.push(tag);
    }
    if let Some(tag) = trailing.ape {
        tags.push(tag);
    }
    let mut properties = FileProperties::unknown();
    if options.read_properties {
        input.seek(start);
        let sound = read_sound(input)?;
        properties = sound_properties(&sound, left.wrapping_sub(trailing.ape_size), file);
    }
    Ok((tags, properties))
}
