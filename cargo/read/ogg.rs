// Written by twins.pl from src/read/ogg.rt: change that one.
//! Ogg pages, and the three formats in them.

use std::time::Duration;

use crate::config::ParseOptions;
use crate::error::{Result, invalid};
use crate::file::FileType;
use crate::properties::{ChannelMask, FileProperties};
use crate::read::bytes::{bitrate, byte, div_round, rest, starts_with, u32_le};
use crate::read::comments::read_comments;
use crate::read::stream::{Input, Source, read_up_to, read_vec};
use crate::tag::Tag;

struct Page {
    /// How many samples there are up to this page's end.
    samples: u64,
    /// The lengths of its segments.
    segments: Vec<u8>,
}

/// Why there is no page.
enum NoPage {
    /// The bytes are there, and are no page's.
    Bad,
    Short,
}

fn read_page<S: Source>(input: &mut Input<S>) -> std::result::Result<Page, NoPage> {
    let mut header = [0u8; 27];
    let count = read_up_to(input, header.as_mut_slice());
    let header = header.as_slice();
    if count < 4 {
        return Err(NoPage::Short);
    }
    if !starts_with(header, b"OggS") {
        return Err(NoPage::Bad);
    }
    if count < 5 {
        return Err(NoPage::Short);
    }
    if byte(header, 4) != 0 {
        return Err(NoPage::Bad);
    }
    if count < 27 {
        return Err(NoPage::Short);
    }
    if byte(header, 26) == 0 {
        return Err(NoPage::Bad);
    }
    let low = u32_le(header, 6).unwrap_or(0) as u64;
    let high = u32_le(header, 10).unwrap_or(0) as u64;
    match read_vec(input, byte(header, 26) as usize) {
        Ok(segments) => Ok(Page { samples: high << 32 | low, segments }),
        Err(_) => Err(NoPage::Short),
    }
}

/// The first `count` packets. The input stops after the last one's page.
fn read_packets<S: Source>(input: &mut Input<S>, count: usize) -> Result<Vec<Vec<u8>>> {
    let mut packets = Vec::new();
    let mut packet = Vec::new();
    // Each page has 27 bytes or more.
    for _ in 0..input.len() {
        // Pages end where one cannot be read, but a page that starts has to be whole.
        let Ok(page) = read_page(input) else {
            break;
        };
        for &len in &page.segments {
            let mut segment = read_vec(input, len as usize)?;
            if packets.len() < count {
                packet.append(&mut segment);
                if len < 255 {
                    packets.push(std::mem::take(&mut packet));
                }
            }
        }
        if packets.len() >= count {
            return Ok(packets);
        }
    }
    invalid("too few packets")
}

/// The place of the last `OggS` that lies between these two.
fn find_last<S: Source>(input: &mut Input<S>, from: u64, to: u64) -> Option<u64> {
    const STEP: u64 = 16_256;
    let mut end = to;
    for _ in 0..to {
        if end <= from || end - from < 4 {
            return None;
        }
        let size = (end - from).min(STEP);
        input.seek(end - size);
        let window = read_vec(input, size as usize).ok()?;
        let window = window.as_slice();
        let mut at = window.len().saturating_sub(3);
        for _ in 0..window.len() {
            if at == 0 {
                break;
            }
            at -= 1;
            if byte(window, at) == b'O' && starts_with(rest(window, at), b"OggS") {
                return Some((end - size).saturating_add(at as u64));
            }
        }
        // The next window ends with the first three bytes of this one.
        end -= (size - 3).max(1);
    }
    None
}

/// How many samples there are up to the end of the last page, if that is whole. Pages that come before
/// `header_end` count only if nothing that comes later looks like one.
fn last_samples<S: Source>(input: &mut Input<S>, header_end: u64) -> Option<u64> {
    let len = input.len();
    let mut at = find_last(input, 0, len)?;
    for _ in 0..len {
        input.seek(at);
        match read_page(input) {
            Ok(page) => {
                let mut size = 0usize;
                for &len in &page.segments {
                    size = size.saturating_add(len as usize);
                }
                return if read_vec(input, size).is_ok() { Some(page.samples) } else { None };
            }
            Err(NoPage::Short) => return None,
            Err(NoPage::Bad) => at = find_last(input, header_end, at)?,
        }
    }
    None
}

/// What the packets and pages say of the audio.
struct Stream {
    first_samples: u64,
    last_samples: Option<u64>,
    file: u64,
    headers: u64,
}

fn vorbis_properties(packet: &[u8], stream: &Stream) -> Option<FileProperties> {
    let data = rest(packet, 7);
    let channels = byte(data, 4);
    let sample_rate = u32_le(data, 5)?;
    let nominal = u32_le(data, 13)? as i32;
    u32_le(data, 17)?;
    let mut millis = 1000;
    let mut known = 0;
    if let Some(last) = stream.last_samples {
        let samples = last.saturating_sub(stream.first_samples);
        if sample_rate > 0 && samples > 0 {
            let rate = sample_rate as u128;
            millis = ((samples as u128 * 1000 + rate / 2) / rate) as u64;
            known = millis;
        }
    }
    Some(FileProperties {
        duration: Duration::from_millis(known),
        overall_bitrate: Some(bitrate(stream.file, millis)),
        audio_bitrate: Some(if nominal > 0 { nominal as u32 / 1000 } else { 0 }),
        sample_rate: Some(sample_rate),
        bit_depth: None,
        channels: Some(channels),
        channel_mask: None,
    })
}

fn opus_properties(packet: &[u8], stream: &Stream) -> Option<FileProperties> {
    let data = rest(packet, 8);
    if data.len() < 11 {
        return None;
    }
    let channels = byte(data, 1);
    let skipped = byte(data, 2) as u64 | (byte(data, 3) as u64) << 8;
    let sample_rate = u32_le(data, 4)?;
    let family = byte(data, 10);
    if family > 1 || family == 0 && channels > 2 || channels > 8 {
        return None;
    }
    let (mut known, mut overall, mut audio) = (0, 0, 0);
    if let Some(last) = stream.last_samples {
        let samples = last.saturating_sub(stream.first_samples).saturating_sub(skipped);
        if samples > 0 {
            known = div_round(samples.wrapping_mul(1000), 48_000);
            overall = bitrate(stream.file, known);
            audio = bitrate(stream.file.wrapping_sub(stream.headers), known);
        }
    }
    Some(FileProperties {
        duration: Duration::from_millis(known),
        overall_bitrate: Some(overall),
        audio_bitrate: Some(audio),
        sample_rate: Some(sample_rate),
        bit_depth: None,
        channels: Some(channels),
        channel_mask: Some(ChannelMask::from_opus_channels(channels)?),
    })
}

fn speex_properties(packet: &[u8], stream: &Stream) -> Option<FileProperties> {
    if packet.len() < 80 || u32_le(packet, 28)? > 1 {
        return None;
    }
    let sample_rate = u32_le(packet, 36)?;
    let channels = u32_le(packet, 48)?;
    if channels != 1 && channels != 2 {
        return None;
    }
    let nominal = u32_le(packet, 52)? as i32;
    let mut millis = 1000;
    let mut known = 0;
    if let Some(last) = stream.last_samples {
        let samples = last.saturating_sub(stream.first_samples);
        if sample_rate > 0 && samples > 0 {
            millis = div_round(samples.wrapping_mul(1000), sample_rate as u64);
            known = millis;
        }
    }
    let (overall, audio) = if nominal > 0 {
        (bitrate(stream.file, millis), nominal as u32 / 1000)
    } else {
        let sound = stream.file.saturating_sub(stream.headers);
        (
            div_round(stream.file.saturating_mul(8), millis) as u32,
            div_round(sound.saturating_mul(8), millis) as u32,
        )
    };
    Some(FileProperties {
        duration: Duration::from_millis(known),
        overall_bitrate: Some(overall),
        audio_bitrate: Some(audio),
        sample_rate: Some(sample_rate),
        bit_depth: None,
        channels: Some(channels as u8),
        channel_mask: None,
    })
}

pub fn read<S: Source>(
    input: &mut Input<S>,
    file_type: FileType,
    options: ParseOptions,
) -> Result<(Vec<Tag>, FileProperties)> {
    let first = input.position();
    let first_samples = match read_page(input) {
        Ok(page) => page.samples,
        Err(_) => return invalid("page is missing a magic signature"),
    };
    input.seek(first);
    let count = match file_type {
        FileType::Opus | FileType::Speex => 2,
        _ => 3,
    };
    let packets = read_packets(input, count)?;
    let (Some(identification), Some(comment)) = (packets.get(0), packets.get(1)) else {
        return invalid("too few packets");
    };
    let (identification, comment) = (identification.as_slice(), comment.as_slice());
    let (is_right, skipped) = match file_type {
        FileType::Opus => (starts_with(identification, b"OpusHead") && starts_with(comment, b"OpusTags"), 8),
        FileType::Speex => (starts_with(identification, b"Speex   "), 0),
        _ => (starts_with(identification, b"\x01vorbis") && starts_with(comment, b"\x03vorbis"), 7),
    };
    if !is_right {
        return invalid("file missing magic signature");
    }
    let mut tags = Vec::new();
    tags.push(read_comments(rest(comment, skipped))?);

    let mut properties = FileProperties::unknown();
    if options.read_properties {
        let header_end = input.position();
        let stream = Stream {
            first_samples,
            last_samples: last_samples(input, header_end),
            file: input.len(),
            headers: identification.len() as u64 + comment.len() as u64,
        };
        let read = match file_type {
            FileType::Opus => opus_properties(identification, &stream),
            FileType::Speex => speex_properties(identification, &stream),
            _ => vorbis_properties(identification, &stream),
        };
        match read {
            Some(read) => properties = read,
            None => return invalid("invalid identification header"),
        }
    }
    Ok((tags, properties))
}
