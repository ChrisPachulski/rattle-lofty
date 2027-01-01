// Written by twins.pl from src/read/wavpack.rt: change that one.
//! WavPack.

use std::time::Duration;

use crate::config::ParseOptions;
use crate::error::Result;
use crate::properties::{ChannelMask, FileProperties};
use crate::read::ape::{rate, read_trailing};
use crate::read::bytes::{byte, part, rest, starts_with, u16_le, u32_le};
use crate::read::stream::{Input, Source, read_vec};
use crate::tag::Tag;

const SAMPLE_RATES: [u32; 16] =
    [6000, 8000, 9600, 11025, 12000, 16000, 22050, 24000, 32000, 44100, 48000, 64000, 88200, 96000, 192_000, 0];
const FINAL_BLOCK: u32 = 0x1000;

struct Sound {
    sample_rate: u32,
    channels: u16,
    channel_mask: u32,
    bit_depth: u8,
    sample_count: u32,
}

fn u24_le(data: &[u8], at: usize) -> u32 {
    let data = rest(data, at);
    byte(data, 0) as u32 | (byte(data, 1) as u32) << 8 | (byte(data, 2) as u32) << 16
}

/// Reads the pieces of a block that say more of the sound. `None` means that one is wrong; what came before it
/// counts all the same.
fn read_pieces(data: &[u8], sound: &mut Sound) -> Option<()> {
    let mut left = data;
    for _ in 0..data.len() {
        if left.len() < 2 {
            break;
        }
        let id = left[0];
        let mut size = left[1] as usize * 2;
        left = rest(left, 2);
        if id & 0x80 != 0 {
            if left.len() < 2 {
                return None;
            }
            size += left[0] as usize * 512 + left[1] as usize * 131_072;
            left = rest(left, 2);
        }
        if size == 0 {
            continue;
        }
        if size > left.len() {
            return None;
        }
        let is_odd = id & 0x40 != 0;
        let content = part(left, 0, if is_odd { size - 1 } else { size });
        let count = content.len();
        // What lofty reads of a number may lie past the content.
        match id & 0x3f {
            0x27 => {
                if count < 3 {
                    return None;
                }
                sound.sample_rate = u24_le(left, 0);
            }
            0x0e => {
                if count <= 1 {
                    return None;
                }
                let power = left[0];
                if power > 30 {
                    return Some(());
                }
                sound.sample_rate = sound.sample_rate.wrapping_mul(1u32.checked_shl(power as u32).unwrap_or(0));
            }
            0x0d => {
                if count <= 1 {
                    return None;
                }
                let channels = left[0] as u16;
                let more = ((byte(left, 1) & 0xf) as u16) << 8;
                sound.channels = channels;
                match count {
                    2 => sound.channel_mask = byte(left, 1) as u32,
                    3 => sound.channel_mask = u16_le(left, 1) as u32,
                    4 => sound.channel_mask = u24_le(left, 1),
                    5 => sound.channel_mask = u32_le(left, 1).unwrap_or(0),
                    6 => {
                        sound.channels = (channels | more).wrapping_add(1);
                        sound.channel_mask = u24_le(left, 2);
                    }
                    7 => {
                        sound.channels = (channels | more).wrapping_add(1);
                        sound.channel_mask = u32_le(left, 2).unwrap_or(0);
                    }
                    _ => return None,
                }
            }
            _ => {}
        }
        // After channels lofty goes one byte too far.
        let used = count.saturating_add(if id & 0x3f == 0x0d { 1 } else { 0 });
        let used = used.saturating_add(if is_odd { 1 } else { 0 });
        if used > left.len() {
            return None;
        }
        left = rest(left, used);
    }
    Some(())
}

/// Reads blocks up to the first that is the last of a set and has samples.
fn read_blocks<S: Source>(input: &mut Input<S>) -> Result<Sound> {
    let mut sound = Sound { sample_rate: 0, channels: 0, channel_mask: 0, bit_depth: 0, sample_count: 0 };
    let mut at = 0u64;
    // Each block has 32 bytes or more.
    for _ in 0..input.len() {
        input.seek(at);
        // lofty reads all but the checksum that ends the header, and doesn't mind if that is missing.
        let Ok(header) = read_vec(input, 28) else {
            break;
        };
        input.skip(4);
        let header = header.as_slice();
        let size = u32_le(header, 4).unwrap_or(0);
        if !starts_with(header, b"wvpk") || size < 24 || size > 1_048_576 {
            break;
        }
        let version = u16_le(header, 8);
        let sample_count = u32_le(header, 12).unwrap_or(0);
        let samples = u32_le(header, 20).unwrap_or(0);
        let flags = u32_le(header, 24).unwrap_or(0);
        let rate_index = (flags >> 23 & 0xf) as usize;
        sound.sample_rate = SAMPLE_RATES[rate_index];
        if rate_index == 15 || flags >> 31 != 0 {
            let content = read_vec(input, size as usize - 24)?;
            if read_pieces(content.as_slice(), &mut sound).is_none() {
                break;
            }
            if rate_index == 15 && sound.sample_rate == 0 {
                break;
            }
        }
        if flags & 0x800 != 0 {
            if version < 0x402 || version > 0x410 {
                break;
            }
            sound.sample_count = sample_count;
            sound.bit_depth = ((flags & 3) * 8 + 8).saturating_sub(flags >> 13 & 0x1f) as u8;
            if flags & FINAL_BLOCK != 0 {
                let is_mono = flags & 4 != 0;
                sound.channels = if is_mono { 1 } else { 2 };
                sound.channel_mask = if is_mono { 0b100 } else { 0b11 };
            }
        }
        if samples != 0 && flags & FINAL_BLOCK != 0 {
            break;
        }
        at = at.saturating_add(size as u64 + 8);
    }
    Ok(sound)
}

pub fn read<S: Source>(input: &mut Input<S>, options: ParseOptions) -> Result<(Vec<Tag>, FileProperties)> {
    let file = input.len();
    let mut left = file;
    let trailing = read_trailing(input, &mut left)?;
    let mut tags = Vec::new();
    if let Some(tag) = trailing.id3v1 {
        tags.push(tag);
    }
    if let Some(tag) = trailing.ape {
        tags.push(tag);
    }
    let mut properties = FileProperties::unknown();
    if options.read_properties {
        let sound = read_blocks(input)?;
        properties.overall_bitrate = Some(0);
        properties.audio_bitrate = Some(0);
        properties.sample_rate = Some(sound.sample_rate);
        properties.bit_depth = Some(sound.bit_depth);
        properties.channels = Some(sound.channels as u8);
        if sound.channel_mask != 0 {
            properties.channel_mask = Some(ChannelMask(sound.channel_mask));
        }
        if sound.sample_count != u32::MAX && sound.sample_count != 0 && sound.sample_rate != 0 {
            let millis = sound.sample_count as f64 * 1000.0 / sound.sample_rate as f64;
            properties.duration = Duration::from_millis((millis + 0.5) as u64);
            properties.audio_bitrate = Some(rate(left.wrapping_sub(trailing.ape_size), millis));
            properties.overall_bitrate = Some(rate(file, millis));
        }
    }
    Ok((tags, properties))
}
