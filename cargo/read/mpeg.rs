// Written by twins.pl from src/read/mpeg.rt: change that one.
//! MPEG audio and ADTS (raw AAC), which both are frames with tags around them.

use std::time::Duration;

use crate::config::{MAX_JUNK_BYTES, ParseOptions};
use crate::error::{Result, invalid};
use crate::properties::{ChannelMask, FileProperties};
use crate::read::ape;
use crate::read::bytes::{bitrate, byte, div_round, same, starts_with, u32_be};
use crate::read::id3::{self, Header, Id3v2};
use crate::read::stream::{Input, Source, read_exact, read_u8, read_u32_be, read_up_to, read_vec};
use crate::tag::Tag;

/// Kilobits per second by version (1, then 2 and 2.5), layer and index.
const BITRATES: [[[u32; 16]; 3]; 2] = [
    [
        [0, 32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448, 0],
        [0, 32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384, 0],
        [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 0],
    ],
    [
        [0, 32, 48, 56, 64, 80, 96, 112, 128, 144, 160, 176, 192, 224, 256, 0],
        [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160, 0],
        [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160, 0],
    ],
];

const ADTS_SAMPLE_RATES: [u32; 16] =
    [96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350, 0, 0, 0];

/// Finds the next 11 set bits and gives their place. The input stops two bytes past that.
fn find_sync<S: Source>(input: &mut Input<S>) -> Option<u64> {
    for _ in 0..input.len() {
        let start = input.position();
        let mut buffer = [0u8; 256];
        let count = read_up_to(input, buffer.as_mut_slice());
        let bytes = buffer.as_slice();
        if count < 2 {
            return None;
        }
        for at in 0..count - 1 {
            if byte(bytes, at) == 0xff && byte(bytes, at + 1) >> 5 == 0b111 {
                let found = start.saturating_add(at as u64);
                input.seek(found.saturating_add(2));
                return Some(found);
            }
        }
        // The last byte may be the first of a pair.
        input.seek(start.saturating_add(count as u64 - 1));
    }
    None
}

#[derive(Clone, Copy)]
enum Next {
    Same,
    Different,
    Unknown,
}

/// Compares the header `ahead` bytes on with `header`, as far as `mask` says, and stops before it.
fn compare_next<S: Source>(input: &mut Input<S>, ahead: u32, header: u32, mask: u32) -> Next {
    input.skip(ahead as u64);
    let Ok(next) = read_u32_be(input) else {
        return Next::Unknown;
    };
    input.back(4);
    if header & mask == next & mask { Next::Same } else { Next::Different }
}

/// What the header of an MPEG frame says.
#[derive(Clone, Copy)]
struct Frame {
    /// The bits for the version, 3 for version 1, and for the layer, 3 for layer 1.
    version: u32,
    layer: u32,
    sample_rate: u32,
    bitrate: u32,
    samples: u32,
    len: u32,
    /// How many bytes come before a Xing header.
    data_start: u32,
    mode: u32,
}

fn read_frame(header: u32) -> Option<Frame> {
    let (version, layer) = (header >> 19 & 3, header >> 17 & 3);
    if version == 1 || layer == 0 {
        return None;
    }
    let is_first = version == 3;
    let bitrate = BITRATES[if is_first { 0 } else { 1 }][3 - layer as usize][(header >> 12 & 15) as usize];
    let base = match header >> 10 & 3 {
        0 => 44100,
        1 => 48000,
        2 => 32000,
        _ => return None,
    };
    if bitrate == 0 {
        return None;
    }
    let sample_rate = base
        / match version {
            3 => 1,
            2 => 2,
            _ => 4,
        };
    let samples = if layer == 3 {
        384
    } else if layer == 1 && !is_first {
        576
    } else {
        1152
    };
    let padding = if header >> 9 & 1 == 0 {
        0
    } else if layer == 3 {
        4
    } else {
        1
    };
    let mode = header >> 6 & 3;
    let side = match (is_first, mode == 3) {
        (true, false) => 32,
        (true, true) | (false, false) => 17,
        (false, true) => 9,
    };
    let bytes: u32 = samples * bitrate * 125;
    let len = bytes.checked_div(sample_rate).unwrap_or(0) + padding;
    Some(Frame { version, layer, sample_rate, bitrate, samples, len, data_start: side + 4, mode })
}

/// The next frame that another like it follows, and its place.
fn find_frame<S: Source>(input: &mut Input<S>) -> Result<Option<(Frame, u64)>> {
    for _ in 0..input.len() {
        let Some(start) = find_sync(input) else {
            break;
        };
        input.seek(start);
        let header = read_u32_be(input)?;
        if let Some(frame) = read_frame(header) {
            match compare_next(input, frame.len.saturating_sub(4), header, 0xfffe_0c00) {
                Next::Same => return Ok(Some((frame, start))),
                Next::Unknown => return Ok(None),
                Next::Different => {}
            }
        }
    }
    Ok(None)
}

fn skip_zeros<S: Source>(input: &mut Input<S>) -> Result<()> {
    for _ in 0..input.len() {
        if read_u8(input)? != 0 {
            input.back(1);
            return Ok(());
        }
    }
    invalid("file is empty")
}

/// Reads a tag and its footer. Like lofty, this forgets the footer of any tag but the first.
fn read_id3v2<S: Source>(input: &mut Input<S>, found: &mut Option<Id3v2>) -> Result<Header> {
    input.back(4);
    let (header, tag) = id3::read_tag(input)?;
    match found {
        Some(first) => first.append(tag),
        None => {
            *found = Some(tag);
            if header.footer {
                input.skip(10);
            }
        }
    }
    Ok(header)
}

/// How many frames and bytes there are, if the first frame says so.
struct Vbr {
    frames: u32,
    size: u32,
    /// Whether all frames have the same bitrate.
    is_constant: bool,
}

fn read_vbr(data: &[u8]) -> Option<Vbr> {
    let is_constant = starts_with(data, b"Info");
    if is_constant || starts_with(data, b"Xing") {
        if byte(data, 7) & 3 != 3 {
            return None;
        }
        return Some(Vbr { frames: u32_be(data, 8)?, size: u32_be(data, 12)?, is_constant });
    }
    if starts_with(data, b"VBRI") {
        return Some(Vbr { frames: u32_be(data, 14)?, size: u32_be(data, 10)?, is_constant: false });
    }
    None
}

/// The last frame before `end` that is like `first`, and the place where the search stopped.
fn find_last_frame<S: Source>(input: &mut Input<S>, first: &Frame, end: u64) -> Option<(Frame, u64)> {
    let mut at = end;
    for _ in 0..end {
        if at == 0 {
            break;
        }
        let size = at.min(1024);
        at -= size;
        input.seek(at);
        let window = read_vec(input, size as usize).ok()?;
        let window = window.as_slice();
        let mut place = window.len().saturating_sub(3);
        for _ in 0..window.len() {
            if place == 0 {
                break;
            }
            place -= 1;
            if byte(window, place) != 0xff || byte(window, place + 1) >> 5 != 0b111 {
                continue;
            }
            if let Some(frame) = read_frame(u32_be(window, place).unwrap_or(0)) {
                at = at.saturating_add(place as u64);
                if frame.version == first.version
                    && frame.layer == first.layer
                    && frame.sample_rate == first.sample_rate
                {
                    return Some((frame, at));
                }
                break;
            }
        }
    }
    None
}

fn mpeg_properties<S: Source>(
    input: &mut Input<S>,
    frame: &Frame,
    start: u64,
    end: u64,
) -> Result<FileProperties> {
    let file = input.len();
    input.seek(start.saturating_add(frame.data_start as u64));
    let header = read_vec(input, 32)?;
    let vbr = read_vbr(header.as_slice());
    let mut properties = FileProperties::unknown();
    properties.sample_rate = Some(frame.sample_rate);
    properties.channels = Some(if frame.mode == 3 { 1 } else { 2 });
    // The two channels of mode 2 have nothing to do with each other.
    if frame.mode != 2 {
        properties.channel_mask = ChannelMask::from_opus_channels(if frame.mode == 3 { 1 } else { 2 });
    }
    properties.overall_bitrate = Some(0);
    properties.audio_bitrate = Some(0);
    let mut is_constant = false;
    if let Some(vbr) = vbr {
        if vbr.frames > 0 && vbr.size > 0 {
            let samples = (frame.samples as u64 * 1000).wrapping_mul(vbr.frames as u64);
            let millis = div_round(samples, frame.sample_rate as u64);
            properties.duration = Duration::from_millis(millis);
            properties.overall_bitrate = Some(bitrate(file, millis));
            properties.audio_bitrate = Some(bitrate(vbr.size as u64, millis));
            return Ok(properties);
        }
        is_constant = vbr.is_constant;
    }
    if is_constant {
        properties.audio_bitrate = Some(frame.bitrate);
    }
    let Some((last, last_start)) = find_last_frame(input, frame, end) else {
        return Ok(properties);
    };
    let stream_end = last_start.saturating_add(last.len as u64);
    if stream_end < start {
        return Ok(properties);
    }
    let millis = div_round((stream_end - start).wrapping_mul(8), frame.bitrate as u64);
    properties.audio_bitrate = Some(frame.bitrate);
    properties.duration = Duration::from_millis(millis);
    properties.overall_bitrate = Some(file.saturating_mul(8).checked_div(millis).unwrap_or(0) as u32);
    Ok(properties)
}

/// The tags that come before the sound.
struct Leading {
    id3v2: Option<Id3v2>,
    ape: Option<Tag>,
    first: Option<(Frame, u64)>,
}

fn read_leading<S: Source>(input: &mut Input<S>) -> Result<Leading> {
    let mut leading = Leading { id3v2: None, ape: None, first: None };
    skip_zeros(input)?;
    let mut magic = [0u8; 4];
    // Each tag has ten bytes or more.
    for _ in 0..input.len() {
        if read_exact(input, magic.as_mut_slice()).is_err() {
            break;
        }
        if starts_with(magic.as_slice(), b"ID3") {
            read_id3v2(input, &mut leading.id3v2)?;
        } else if same(magic.as_slice(), b"APET") {
            read_exact(input, magic.as_mut_slice())?;
            if !same(magic.as_slice(), b"AGEX") {
                return invalid("no APE tag");
            }
            let header = ape::read_header(input, false)?;
            leading.ape = Some(ape::read_items(input, header)?);
        } else {
            input.back(4);
            let Some((frame, start)) = find_frame(input)? else {
                break;
            };
            if leading.id3v2.is_none() && start > 0 {
                input.seek(0);
                leading.id3v2 = id3::find_in_junk(input, start.min(MAX_JUNK_BYTES))?;
            }
            leading.first = Some((frame, start));
            break;
        }
    }
    Ok(leading)
}

pub fn read<S: Source>(input: &mut Input<S>, options: ParseOptions) -> Result<(Vec<Tag>, FileProperties)> {
    let leading = read_leading(input)?;
    let id3v1 = id3::find_id3v1(input)?;
    id3::check_lyrics3v2(input)?;
    let mut ape = leading.ape;
    let mut end = input.position();
    if let Some((header, tag)) = ape::read_tag_that_ends_here(input)? {
        ape = Some(tag);
        end = input.position();
        if end < header.size as u64 {
            return invalid("APE tag has a bad size");
        }
        end -= header.size as u64;
    }

    let mut tags = Vec::new();
    if let Some(tag) = leading.id3v2 {
        tags.push(tag.into_tag());
    }
    if let Some(tag) = id3v1 {
        tags.push(tag);
    }
    if let Some(tag) = ape {
        tags.push(tag);
    }
    let mut properties = FileProperties::unknown();
    if options.read_properties {
        let Some((frame, start)) = leading.first else {
            return invalid("file contains an invalid frame");
        };
        properties = mpeg_properties(input, &frame, start, end)?;
    }
    Ok((tags, properties))
}

/// What the header of an ADTS frame says.
#[derive(Clone, Copy)]
struct AdtsFrame {
    sample_rate: u32,
    channels: u8,
    bitrate: u32,
    len: u32,
}

/// The next frame that another like it follows, and where it ends by its own account.
fn find_adts_frame<S: Source>(input: &mut Input<S>) -> Result<Option<(AdtsFrame, u64)>> {
    for _ in 0..input.len() {
        let Some(start) = find_sync(input) else {
            break;
        };
        input.seek(start);
        let header = read_vec(input, 7)?;
        let header = header.as_slice();
        let (flags, sound, mode) = (byte(header, 1), byte(header, 2), byte(header, 3));
        let index = (sound >> 2 & 15) as usize;
        if index == 15 {
            return invalid("file contains an invalid sample frequency index");
        }
        let sample_rate = ADTS_SAMPLE_RATES[index];
        let has_crc = flags & 1 == 0;
        if has_crc {
            input.skip(2);
        }
        let len = ((mode & 3) as u32) << 11 | (byte(header, 4) as u32) << 3 | byte(header, 5) as u32 >> 5;
        let frame = AdtsFrame {
            sample_rate,
            channels: (sound & 1) << 2 | mode >> 6,
            bitrate: len.wrapping_mul(sample_rate) / 1024 * 8 / 1024,
            len,
        };
        let ahead = len.saturating_sub(if has_crc { 9 } else { 7 });
        match compare_next(input, ahead, u32_be(header, 0).unwrap_or(0), 0xffff_ffe0) {
            Next::Same => return Ok(Some((frame, start.saturating_add(len as u64)))),
            Next::Unknown => return Ok(None),
            Next::Different => {}
        }
    }
    Ok(None)
}

fn aac_properties<S: Source>(
    input: &mut Input<S>,
    first: AdtsFrame,
    first_end: u64,
    stream: u64,
) -> Result<FileProperties> {
    if first.bitrate == 0 {
        return invalid("file specifies a bitrate of 0");
    }
    input.seek(first_end);
    let mut total = first.bitrate;
    let mut count = 1u32;
    for _ in 0..input.len() {
        let Some((frame, end)) = find_adts_frame(input)? else {
            break;
        };
        if frame.len == 0 {
            return invalid("ADTS frame declares no content");
        }
        total = total.wrapping_add(frame.bitrate);
        count = count.saturating_add(1);
        input.seek(end);
    }
    let bitrate = total.checked_div(count).unwrap_or(0);
    let mut properties = FileProperties::unknown();
    properties.sample_rate = Some(first.sample_rate);
    properties.channels = Some(first.channels);
    properties.channel_mask = ChannelMask::from_mp4_channels(first.channels);
    properties.overall_bitrate = Some(bitrate);
    properties.audio_bitrate = Some(bitrate);
    let millis = stream.wrapping_mul(8).checked_div(bitrate as u64).unwrap_or(0);
    properties.duration = Duration::from_millis(millis);
    Ok(properties)
}

pub fn read_aac<S: Source>(input: &mut Input<S>, options: ParseOptions) -> Result<(Vec<Tag>, FileProperties)> {
    skip_zeros(input)?;
    let mut left = input.len();
    let mut id3v2: Option<Id3v2> = None;
    let mut first = None;
    let mut magic = [0u8; 4];
    for _ in 0..input.len() {
        if read_exact(input, magic.as_mut_slice()).is_err() {
            break;
        }
        if starts_with(magic.as_slice(), b"ID3") {
            let is_first = id3v2.is_none();
            let header = read_id3v2(input, &mut id3v2)?;
            ape::take(&mut left, header.size as u64)?;
            if is_first && header.footer {
                ape::take(&mut left, 10)?;
            }
        } else {
            input.back(4);
            first = find_adts_frame(input)?;
            if first.is_some() {
                break;
            }
        }
    }
    let id3v1 = id3::find_id3v1(input)?;
    if id3v1.is_some() {
        ape::take(&mut left, 128)?;
    }

    let mut tags = Vec::new();
    if let Some(tag) = id3v2 {
        tags.push(tag.into_tag());
    }
    if let Some(tag) = id3v1 {
        tags.push(tag);
    }
    let mut properties = FileProperties::unknown();
    if options.read_properties {
        let Some((first, end)) = first else {
            return invalid("file contains an invalid frame");
        };
        properties = aac_properties(input, first, end, left)?;
    }
    Ok((tags, properties))
}
