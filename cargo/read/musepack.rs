// Written by twins.pl from src/read/musepack.rt: change that one.
//! Musepack, of stream versions 4 to 8.

use std::time::Duration;

use crate::config::ParseOptions;
use crate::error::{Result, invalid};
use crate::properties::FileProperties;
use crate::read::ape::{read_leading, read_trailing, take};
use crate::read::bytes::{byte, div_round, rest, same, starts_with, u32_le};
use crate::read::stream::{Input, Source, read_available, read_exact, read_u8, read_vec};
use crate::tag::Tag;

/// How many samples a frame has.
const FRAME_LENGTH: u64 = 36 * 32;
const SYNTH_DELAY: u64 = 481;

fn sample_rate(index: u8) -> u32 {
    match index {
        0 => 44100,
        1 => 48000,
        2 => 37800,
        3 => 32000,
        _ => 0,
    }
}

fn properties_of(channels: u8, sample_rate: u32, millis: u64, bitrate: u32) -> FileProperties {
    let mut properties = FileProperties::unknown();
    properties.duration = Duration::from_millis(millis);
    properties.overall_bitrate = Some(bitrate);
    properties.audio_bitrate = Some(bitrate);
    properties.sample_rate = Some(sample_rate);
    properties.channels = Some(channels);
    properties
}

fn read_old<S: Source>(input: &mut Input<S>, stream: u64) -> Result<FileProperties> {
    let header = read_vec(input, 32)?;
    let first = u32_le(header.as_slice(), 0).unwrap_or(0);
    let second = u32_le(header.as_slice(), 4).unwrap_or(0);
    let version = first >> 11 & 0x3ff;
    if version < 4 || version > 6 {
        return invalid("invalid stream version encountered");
    }
    let mut frames = if version >= 5 { second } else { second >> 16 };
    if version < 6 {
        frames = frames.saturating_sub(1);
    }
    if frames == 0 {
        return Ok(properties_of(2, 44100, 0, first >> 23));
    }
    let samples = frames as u64 * FRAME_LENGTH;
    let millis = div_round(samples.saturating_sub(SYNTH_DELAY).wrapping_mul(1000), 44100);
    let bitrate = stream as f64 * 8.0 * 44100.0 / samples.saturating_sub(576) as f64 / FRAME_LENGTH as f64;
    Ok(properties_of(2, 44100, millis, bitrate as u32))
}

fn read_sv7<S: Source>(input: &mut Input<S>, stream: u64) -> Result<FileProperties> {
    let header = read_vec(input, 22)?;
    let header = header.as_slice();
    if byte(header, 0) & 0xf != 7 {
        return invalid("expected stream version 7");
    }
    let frames = u32_le(header, 1).unwrap_or(0);
    let rate = sample_rate(byte(header, 7) & 3);
    let ending = u32_le(header, 17).unwrap_or(0);
    let is_gapless = ending >> 31 != 0;
    let last_frame = if is_gapless { (ending >> 20 & 0x7ff) as u64 } else { 0 };
    if last_frame > FRAME_LENGTH {
        return invalid("too much data");
    }
    if rate == 0 || frames == 0 {
        return Ok(properties_of(2, rate, 0, 0));
    }
    let per_frame = FRAME_LENGTH as f64 / rate as f64;
    let millis = frames as f64 * per_frame * 1000.0;
    let missing = if is_gapless { FRAME_LENGTH.saturating_sub(last_frame) } else { SYNTH_DELAY };
    let samples = (frames as u64 * FRAME_LENGTH).saturating_sub(missing);
    let bits = stream.wrapping_mul(8).wrapping_mul(rate as u64);
    let bitrate = bits.checked_div(samples.wrapping_mul(1000)).unwrap_or(0);
    Ok(properties_of(2, rate, millis as u64, bitrate as u32))
}

/// Reads a number that has seven bits in each byte. Gives it with its length.
fn read_size<S: Source>(input: &mut Input<S>) -> Result<(u64, u64)> {
    let mut size = 0u64;
    for count in 0..9u64 {
        let byte = read_u8(input)?;
        size = size << 7 | (byte & 0x7f) as u64;
        if byte & 0x80 == 0 {
            return Ok((size, count + 1));
        }
    }
    invalid("too much data")
}

/// The same for a number that is in memory.
fn size_in(data: &[u8]) -> Option<(u64, &[u8])> {
    let mut size = 0u64;
    for at in 0..data.len().min(9) {
        size = size << 7 | (data[at] & 0x7f) as u64;
        if data[at] & 0x80 == 0 {
            return Some((size, rest(data, at + 1)));
        }
    }
    None
}

/// What a stream header says.
#[derive(Clone, Copy)]
struct Stream {
    samples: u64,
    silence: u64,
    sample_rate: u32,
    channels: u8,
}

fn read_stream_header(packet: &[u8]) -> Option<Stream> {
    if packet.len() < 5 {
        return None;
    }
    let (samples, left) = size_in(rest(packet, 5))?;
    let (silence, left) = size_in(left)?;
    if left.len() < 2 {
        return None;
    }
    Some(Stream { samples, silence, sample_rate: sample_rate(left[0] >> 5), channels: (left[1] >> 4) + 1 })
}

fn read_sv8<S: Source>(input: &mut Input<S>) -> Result<FileProperties> {
    let mut stream = Stream { samples: 0, silence: 0, sample_rate: 0, channels: 0 };
    let mut total = 0u64;
    // Each packet has three bytes or more.
    for _ in 0..input.len() {
        let mut key = [0u8; 2];
        if read_exact(input, key.as_mut_slice()).is_err() {
            break;
        }
        if !key[0].is_ascii_uppercase() || !key[1].is_ascii_uppercase() {
            break;
        }
        let Ok((size, size_len)) = read_size(input) else {
            break;
        };
        let size = size.saturating_sub(size_len.saturating_add(2));
        total = total.wrapping_add(size);
        let key = key.as_slice();
        if same(key, b"SE") {
            break;
        }
        // None of these has as much as 64 bytes that count.
        let start = input.position();
        let packet = read_available(input, size.min(64));
        input.seek(start.saturating_add(size));
        if same(key, b"SH") {
            match read_stream_header(packet.as_slice()) {
                Some(read) => stream = read,
                None => return invalid("stream header is too short"),
            }
        } else if same(key, b"RG") && packet.len() < 9 || same(key, b"EI") && packet.len() < 4 {
            return invalid("packet is too short");
        }
    }
    if stream.silence > stream.samples {
        return invalid("beginning silence is greater than the total sample count");
    }
    let samples = stream.samples - stream.silence;
    let rate = stream.sample_rate;
    if rate == 0 || samples == 0 {
        return Ok(properties_of(stream.channels, rate, 0, 0));
    }
    let thousandths = samples.wrapping_mul(1000);
    let millis = div_round(thousandths, rate as u64);
    let bits = total.wrapping_mul(8).wrapping_mul(rate as u64);
    Ok(properties_of(stream.channels, rate, millis, bits.checked_div(thousandths).unwrap_or(0) as u32))
}

pub fn read<S: Source>(input: &mut Input<S>, options: ParseOptions) -> Result<(Vec<Tag>, FileProperties)> {
    let mut left = input.len();
    let id3v2 = read_leading(input, &mut left)?;
    let start = input.position();
    let trailing = read_trailing(input, &mut left)?;
    if trailing.ape.is_some() {
        if input.position() < trailing.ape_size {
            return invalid("APE tag has a bad size");
        }
        take(&mut left, trailing.ape_size)?;
    }
    input.seek(start);
    let magic = read_vec(input, 4)?;

    let mut tags = Vec::new();
    if let Some(tag) = id3v2 {
        tags.push(tag);
    }
    if let Some(tag) = trailing.id3v1 {
        tags.push(tag);
    }
    if let Some(tag) = trailing.ape {
        tags.push(tag);
    }
    let mut properties = FileProperties::unknown();
    if options.read_properties {
        if same(magic.as_slice(), b"MPCK") {
            properties = read_sv8(input)?;
        } else if starts_with(magic.as_slice(), b"MP+") {
            input.back(1);
            properties = read_sv7(input, left)?;
        } else {
            input.back(4);
            properties = read_old(input, left)?;
        }
    }
    Ok((tags, properties))
}
