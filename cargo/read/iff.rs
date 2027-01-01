// Written by twins.pl from src/read/iff.rt: change that one.
//! WAV and AIFF, which are chunks.

use std::time::Duration;

use crate::config::ParseOptions;
use crate::error::{Result, invalid};
use crate::properties::{ChannelMask, FileProperties};
use crate::read::ape::rate;
use crate::read::bytes::{byte, div_round, part, rest, same, u16_be, u16_le, u32_be, u32_le};
use crate::read::id3::{self, Id3v2};
use crate::read::stream::{Input, Source, read_u8, read_vec};
use crate::read::text::{text_of, utf8_decode};
use crate::tag::{ItemKey, Tag, TagType};

/// Printable ASCII with spaces only at the end.
fn is_valid_name(name: &[u8]) -> bool {
    let mut has_spaces = false;
    for &byte in name {
        if byte == b' ' {
            has_spaces = true;
        } else if has_spaces || byte < 0x21 || byte > 0x7e {
            return false;
        }
    }
    true
}

/// The chunks of a file, or of a list in it, with lofty's count of what is left.
struct Chunks {
    big_endian: bool,
    remaining: u64,
    chunk_size: u32,
    chunk_remaining: u32,
}

impl Chunks {
    /// Checks the first 12 bytes, and gives the chunks after them with the form.
    fn start<S: Source>(input: &mut Input<S>, big_endian: bool) -> Result<(Chunks, Vec<u8>)> {
        let mut head = read_vec(input, 12)?;
        let magic: &[u8] = if big_endian { b"FORM" } else { b"RIFF" };
        if !same(part(head.as_slice(), 0, 4), magic) {
            return invalid("unknown file type");
        }
        head = part(head.as_slice(), 8, 4).to_vec();
        Ok((Chunks { big_endian, remaining: input.len().saturating_sub(12), chunk_size: 0, chunk_remaining: 0 }, head))
    }

    /// Goes to the next chunk and gives its name.
    fn next<S: Source>(&mut self, input: &mut Input<S>) -> Result<Option<Vec<u8>>> {
        self.skip(input)?;
        if self.remaining < 8 {
            return Ok(None);
        }
        let name = read_vec(input, 4)?;
        if !is_valid_name(name.as_slice()) {
            self.remaining = 0;
            return Ok(None);
        }
        let size = read_vec(input, 4)?;
        let size = if self.big_endian { u32_be(size.as_slice(), 0) } else { u32_le(size.as_slice(), 0) };
        let size = size.unwrap_or(0);
        if size as u64 > self.remaining {
            self.remaining = 0;
            return Ok(None);
        }
        self.remaining = self.remaining.saturating_sub(8);
        self.chunk_size = size;
        self.chunk_remaining = size;
        Ok(Some(name))
    }

    /// Goes past the rest of the chunk.
    fn skip<S: Source>(&mut self, input: &mut Input<S>) -> Result<()> {
        input.skip(self.chunk_remaining as u64);
        self.remaining = self.remaining.saturating_sub(self.chunk_remaining as u64);
        self.chunk_remaining = 0;
        let size = self.chunk_size;
        self.skip_padding(input, size)?;
        self.chunk_size = 0;
        Ok(())
    }

    /// A chunk of odd size has a byte of padding, unless its writer forgot.
    fn skip_padding<S: Source>(&mut self, input: &mut Input<S>, chunk_size: u32) -> Result<()> {
        if chunk_size % 2 == 0 || self.remaining < 1 {
            return Ok(());
        }
        let padding = read_u8(input)?;
        if padding != 0 && self.remaining > 4 {
            input.back(1);
            let next = read_vec(input, 4)?;
            if is_valid_name(next.as_slice()) {
                input.back(4);
                return Ok(());
            }
            input.back(3);
        }
        self.remaining = self.remaining.saturating_sub(1);
        Ok(())
    }

    /// Reads bytes of the chunk.
    fn read<S: Source>(&mut self, input: &mut Input<S>, len: u32) -> Result<Vec<u8>> {
        if len > self.chunk_remaining {
            return invalid("chunk is too small");
        }
        let out = read_vec(input, len as usize)?;
        self.remaining = self.remaining.saturating_sub(len as u64);
        self.chunk_remaining = self.chunk_remaining.saturating_sub(len);
        Ok(out)
    }

    fn read_all<S: Source>(&mut self, input: &mut Input<S>) -> Result<Vec<u8>> {
        let size = self.chunk_size;
        self.read(input, size)
    }

    fn read_text<S: Source>(&mut self, input: &mut Input<S>) -> Result<String> {
        utf8_decode(self.read_all(input)?.as_slice())
    }

    /// Reads an ID3v2 chunk into `found`.
    fn read_id3v2<S: Source>(&mut self, input: &mut Input<S>, found: &mut Option<Id3v2>) -> Result<()> {
        let content = self.read_all(input)?;
        if content.len() < 10 {
            return Ok(());
        }
        let tag = id3::read_from(content.as_slice(), input.source())?;
        match found {
            Some(first) => first.append(tag),
            None => *found = Some(tag),
        }
        Ok(())
    }

    /// Reads the items of a RIFF INFO list that fills the rest of this chunk.
    fn read_riff_info<S: Source>(&mut self, input: &mut Input<S>, tag: &mut Option<Tag>) -> Result<()> {
        let outer_remaining = self.remaining.saturating_sub(self.chunk_remaining as u64);
        let outer_size = self.chunk_size;
        self.remaining = self.chunk_remaining as u64;
        self.chunk_size = 0;
        self.chunk_remaining = 0;

        // Each item has eight bytes or more.
        for _ in 0..input.len() {
            let Some(name) = self.next(input)? else {
                break;
            };
            // An item that is not UTF-8 is dropped.
            let content = self.read_all(input)?;
            let Ok(text) = utf8_decode(content.as_slice()) else {
                continue;
            };
            let mut items = match tag.take() {
                Some(items) => items,
                None => Tag::new(TagType::RiffInfo),
            };
            if let Ok(name) = std::str::from_utf8(name.as_slice())
                && let Some(key) = ItemKey::from_key(TagType::RiffInfo, name)
            {
                items.push_text(key, without_start_nulls(text.as_str()));
            }
            *tag = Some(items);
        }

        self.skip(input)?;
        input.skip(self.remaining);
        self.remaining = outer_remaining;
        self.chunk_size = 0;
        self.chunk_remaining = 0;
        self.skip_padding(input, outer_size)
    }
}

fn without_start_nulls(text: &str) -> String {
    let bytes = text.as_bytes();
    for at in 0..bytes.len() {
        if bytes[at] != 0 {
            return text_of(rest(bytes, at));
        }
    }
    String::new()
}

/// What the chunks of a WAV file say of its sound.
struct WavSound {
    format: Vec<u8>,
    sample_count: u32,
    stream: u32,
}

fn wav_properties(sound: &WavSound, file: u64) -> Result<FileProperties> {
    let format = sound.format.as_slice();
    if format.len() < 16 {
        return invalid("file does not contain a valid \"fmt \" chunk");
    }
    if sound.stream == 0 {
        return invalid("file does not contain a \"data\" chunk");
    }
    let mut kind = u16_le(format, 0);
    let channels = byte(format, 2);
    let sample_rate = u32_le(format, 4).unwrap_or(0);
    let bytes_per_second = u32_le(format, 8).unwrap_or(0);
    let block = u16_le(format, 12);
    let bits = u16_le(format, 14);
    let mut depth = bits;
    let mut mask = None;
    if kind == 0xfffe {
        if format.len() < 40 {
            return invalid("extensible format has a small \"fmt \" chunk");
        }
        if u16_le(format, 18) > 0 {
            depth = u16_le(format, 18);
        }
        mask = Some(ChannelMask(u32_le(format, 20).unwrap_or(0)));
        kind = u16_le(format, 24);
    }
    if channels == 0 {
        return invalid("file contains 0 channels");
    }
    if bits % 8 != 0 {
        return invalid("bits per sample is not a multiple of 8");
    }
    if depth == 0 {
        depth = (block / channels as u16).saturating_mul(8);
    }
    let is_pcm = kind == 1 || kind == 3;
    let mut samples = sound.sample_count;
    if !is_pcm && samples == 0 {
        return invalid("non-PCM format identified, no \"fact\" chunk found");
    }
    if bits > 0 && (samples == 0 || is_pcm) {
        samples = sound.stream.checked_div(channels as u32 * (bits / 8) as u32).unwrap_or(0);
    }
    let mut millis = 0;
    let mut overall = 0;
    let mut audio = 0;
    if bytes_per_second > 0 {
        audio = div_round(bytes_per_second as u64 * 8, 1000) as u32;
    }
    if sample_rate > 0 && samples > 0 {
        millis = div_round(samples as u64 * 1000, sample_rate as u64);
        if millis > 0 && audio == 0 {
            audio = div_round(sound.stream as u64 * 8, millis) as u32;
        }
    } else if bytes_per_second > 0 {
        millis = div_round(sound.stream as u64 * 1000, bytes_per_second as u64);
    }
    if millis > 0 {
        overall = div_round(file.wrapping_mul(8), millis) as u32;
    }
    Ok(FileProperties {
        duration: Duration::from_millis(millis),
        overall_bitrate: Some(overall),
        audio_bitrate: Some(audio),
        sample_rate: Some(sample_rate),
        bit_depth: Some(depth as u8),
        channels: Some(channels),
        channel_mask: mask,
    })
}

pub fn read_wav<S: Source>(input: &mut Input<S>, options: ParseOptions) -> Result<(Vec<Tag>, FileProperties)> {
    let (mut chunks, form) = Chunks::start(input, false)?;
    if !same(form.as_slice(), b"WAVE") {
        return invalid("unknown file type");
    }
    let mut id3v2: Option<Id3v2> = None;
    let mut info: Option<Tag> = None;
    let mut sound = WavSound { format: Vec::new(), sample_count: 0, stream: 0 };
    // Each chunk has eight bytes or more.
    for _ in 0..input.len() {
        let Some(name) = chunks.next(input)? else {
            break;
        };
        let name = name.as_slice();
        if same(name, b"LIST") {
            if chunks.chunk_size < 4 {
                return invalid("LIST chunk is too small");
            }
            let kind = chunks.read(input, 4)?;
            if !same(kind.as_slice(), b"INFO") {
                continue;
            }
            if chunks.chunk_remaining as u64 > chunks.remaining {
                return invalid("LIST chunk has a bad size");
            }
            chunks.read_riff_info(input, &mut info)?;
        } else if same(name, b"ID3 ") || same(name, b"id3 ") {
            chunks.read_id3v2(input, &mut id3v2)?;
        } else if !options.read_properties {
            continue;
        } else if same(name, b"fmt ") && sound.format.is_empty() {
            sound.format = chunks.read_all(input)?;
        } else if same(name, b"fact") && sound.sample_count == 0 {
            sound.sample_count = u32_le(chunks.read(input, 4)?.as_slice(), 0).unwrap_or(0);
        } else if same(name, b"data") && sound.stream == 0 {
            sound.stream = chunks.chunk_size;
        }
    }
    let mut tags = Vec::new();
    if let Some(tag) = info {
        tags.push(tag);
    }
    if let Some(tag) = id3v2 {
        tags.push(tag.into_tag());
    }
    let mut properties = FileProperties::unknown();
    if options.read_properties {
        properties = wav_properties(&sound, input.position())?;
    }
    Ok((tags, properties))
}

/// The texts of an AIFF file.
struct AiffText {
    name: Option<String>,
    author: Option<String>,
    copyright: Option<String>,
    annotations: Vec<String>,
    comments: Vec<String>,
}

impl AiffText {
    fn into_tag(self) -> Option<Tag> {
        let mut tag = Tag::new(TagType::AiffText);
        let fields = [
            (self.name, ItemKey::TrackTitle),
            (self.author, ItemKey::TrackArtist),
            (self.copyright, ItemKey::CopyrightMessage),
        ];
        for (text, key) in fields {
            if let Some(text) = text {
                tag.push_text(key, text);
            }
        }
        for text in self.annotations {
            tag.push_text(ItemKey::Comment, text);
        }
        for text in self.comments {
            tag.push_text(ItemKey::Comment, text);
        }
        if tag.is_empty() { None } else { Some(tag) }
    }
}

/// Reads the comments of a `COMT` chunk.
fn read_aiff_comments<S: Source>(
    chunks: &mut Chunks,
    input: &mut Input<S>,
    comments: &mut Vec<String>,
) -> Result<()> {
    let count = u16_be(chunks.read(input, 2)?.as_slice(), 0);
    for at in 0..count {
        // A timestamp, a marker and the size of the text.
        let head = chunks.read(input, 8)?;
        let size = u16_be(head.as_slice(), 6);
        let text = utf8_decode(chunks.read(input, size as u32)?.as_slice())?;
        if size % 2 != 0 && at < count - 1 && byte(chunks.read(input, 1)?.as_slice(), 0) != 0 {
            return Ok(());
        }
        comments.push(text);
    }
    Ok(())
}

/// The sample rate of a `COMM` chunk, an 80-bit float.
fn aiff_sample_rate(data: &[u8]) -> Option<u32> {
    let head = u16_be(data, 0);
    let fraction = (u32_be(data, 2)? as u64) << 32 | u32_be(data, 6)? as u64;
    let exponent = (head & 0x7fff) as i64;
    if head >> 15 != 0 || exponent == 0x7fff {
        return None;
    }
    if fraction == 0 {
        return Some(0);
    }
    // lofty puts the exponent in as it is, whether or not a 64-bit float has such a one.
    let bits = ((exponent - 16383 + 1023) as u64) << 52 | (fraction & 0x7fff_ffff_ffff_ffff) >> 11;
    if bits >> 52 >= 0x7ff {
        return None;
    }
    let value = f64::from_bits(bits);
    let whole = value as u32;
    Some(if value - whole as f64 >= 0.5 { whole.saturating_add(1) } else { whole })
}

/// Whether what AIFC adds to a `COMM` chunk can be read.
fn is_compression_valid(data: &[u8]) -> bool {
    let name = part(data, 0, 4);
    for known in [
        "NONE", "ACE2", "ACE8", "MAC3", "MAC6", "sowt", "fl32", "fl64", "alaw", "ulaw", "ULAW", "ALAW", "FL32",
    ] {
        if same(name, known.as_bytes()) {
            return true;
        }
    }
    let size = byte(data, 4) as usize;
    let text = part(data, 5, size);
    text.len() == size && utf8_decode(text).is_ok()
}

fn aiff_properties(sound: &[u8], is_compressed: bool, stream: u32, file: u64) -> Result<FileProperties> {
    if stream == 0 {
        return invalid("file does not contain an \"SSND\" chunk");
    }
    let channels = u16_be(sound, 0);
    if channels == 0 {
        return invalid("file specifies 0 audio channels");
    }
    let frames = u32_be(sound, 2).unwrap_or(0);
    let Some(sample_rate) = aiff_sample_rate(rest(sound, 8)) else {
        return invalid("invalid sample rate");
    };
    if is_compressed && sound.len() >= 23 && !is_compression_valid(rest(sound, 18)) {
        return invalid("compression type is not valid");
    }
    let mut properties = FileProperties::unknown();
    properties.overall_bitrate = Some(0);
    properties.audio_bitrate = Some(0);
    properties.sample_rate = Some(sample_rate);
    properties.bit_depth = Some(byte(sound, 7));
    properties.channels = Some(channels as u8);
    if sample_rate > 0 && frames > 0 {
        let millis = frames as f64 * 1000.0 / sample_rate as f64;
        properties.duration = Duration::from_millis(millis as u64);
        properties.overall_bitrate = Some(rate(file, millis));
        properties.audio_bitrate = Some(rate(stream as u64, millis));
    }
    Ok(properties)
}

pub fn read_aiff<S: Source>(input: &mut Input<S>, options: ParseOptions) -> Result<(Vec<Tag>, FileProperties)> {
    let (mut chunks, form) = Chunks::start(input, true)?;
    let is_compressed = same(form.as_slice(), b"AIFC");
    if !is_compressed && !same(form.as_slice(), b"AIFF") {
        return invalid("unknown file type");
    }
    let mut id3v2: Option<Id3v2> = None;
    let mut text =
        AiffText { name: None, author: None, copyright: None, annotations: Vec::new(), comments: Vec::new() };
    let mut sound = None;
    let mut stream = 0;
    for _ in 0..input.len() {
        let Some(name) = chunks.next(input)? else {
            break;
        };
        let name = name.as_slice();
        if same(name, b"ID3 ") || same(name, b"id3 ") {
            chunks.read_id3v2(input, &mut id3v2)?;
        } else if same(name, b"ANNO") {
            text.annotations.push(chunks.read_text(input)?);
        } else if same(name, b"COMT") && text.comments.is_empty() && chunks.chunk_size >= 2 {
            read_aiff_comments(&mut chunks, input, &mut text.comments)?;
        } else if same(name, b"NAME") && text.name.is_none() {
            text.name = Some(chunks.read_text(input)?);
        } else if same(name, b"AUTH") && text.author.is_none() {
            text.author = Some(chunks.read_text(input)?);
        } else if same(name, b"(c) ") && text.copyright.is_none() {
            text.copyright = Some(chunks.read_text(input)?);
        } else if !options.read_properties {
            continue;
        } else if same(name, b"COMM") && sound.is_none() {
            if chunks.chunk_size < 18 {
                return invalid("COMM chunk is too small");
            }
            sound = Some(chunks.read_all(input)?);
        } else if same(name, b"SSND") {
            stream = chunks.chunk_size;
        }
    }
    let mut tags = Vec::new();
    if let Some(tag) = text.into_tag() {
        tags.push(tag);
    }
    if let Some(tag) = id3v2 {
        tags.push(tag.into_tag());
    }
    let mut properties = FileProperties::unknown();
    if options.read_properties {
        let Some(sound) = sound else {
            return invalid("file does not contain a \"COMM\" chunk");
        };
        properties = aiff_properties(sound.as_slice(), is_compressed, stream, input.position())?;
    }
    Ok((tags, properties))
}
