//! MPEG audio and ADTS (raw AAC), which both are frames with tags around them.

use std::io::{self, Read, Seek, SeekFrom};

use crate::ape;
use crate::config::MAX_JUNK_BYTES;
use crate::error::{Result, invalid};
use crate::id3::{self, Header, Id3v2, parse_id3v2};
use crate::tag::{Tag, TagType};
use crate::util::{position, read_u8, read_u32_be, read_vec, stream_len};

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

pub(crate) fn is_frame_sync(first: u8, second: u8) -> bool {
    first == 0xff && second >> 5 == 0b111
}

/// Finds the next 11 set bits and gives their distance; the reader stops two bytes past their start.
pub(crate) fn search_for_frame_sync(
    reader: &mut dyn Read,
    limit: Option<u64>,
) -> io::Result<Option<u64>> {
    let mut first = 0u8;
    let mut index = 0u64;
    let limit = limit.unwrap_or(u64::MAX);
    while index < limit {
        let byte = match read_u8(reader) {
            Ok(byte) => byte,
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(e),
        };
        if index > 0 && is_frame_sync(first, byte) {
            return Ok(Some(index - 1));
        }
        first = byte;
        index += 1;
    }
    Ok(None)
}

enum Next {
    Same,
    Different,
    Unknown,
}

/// Compares the header `ahead` bytes on with `header`, as far as `mask` says, and stops before it.
fn compare_next<R: Read + Seek>(reader: &mut R, ahead: u32, header: u32, mask: u32) -> Next {
    if reader.seek(SeekFrom::Current(i64::from(ahead))).is_err() {
        return Next::Unknown;
    }
    let Ok(next) = read_u32_be(reader) else {
        return Next::Unknown;
    };
    if reader.seek(SeekFrom::Current(-4)).is_err() {
        return Next::Unknown;
    }
    if header & mask == next & mask { Next::Same } else { Next::Different }
}

/// The length of the frame that has this header, or `None` if the header is not valid.
fn mpeg_frame_len(header: u32) -> Option<u32> {
    let version = (header >> 19) & 0b11;
    let layer = (header >> 17) & 0b11;
    if version == 0b01 || layer == 0 {
        return None;
    }
    let version_index = if version == 0b11 { 0 } else { 1 };
    let layer_index = 3 - layer as usize;
    let bitrate = BITRATES[version_index][layer_index][((header >> 12) & 15) as usize];
    let rate_index = (header >> 10) & 0b11;
    if bitrate == 0 || rate_index == 0b11 {
        return None;
    }
    let mut sample_rate = [44100u32, 48000, 32000][rate_index as usize];
    match version {
        0b10 => sample_rate /= 2,
        0b00 => sample_rate /= 4,
        _ => {}
    }
    let samples: u32 = match (layer_index, version_index) {
        (0, _) => 384,
        (2, 1) => 576,
        _ => 1152,
    };
    let padding = if (header >> 9) & 1 == 0 {
        0
    } else if layer_index == 0 {
        4
    } else {
        1
    };
    Some(samples * bitrate * 125 / sample_rate + padding)
}

/// The position of the next frame that another like it follows.
fn find_mpeg_frame<R: Read + Seek>(reader: &mut R) -> Result<Option<u64>> {
    let mut pos = position(reader)?;
    while let Ok(Some(distance)) = search_for_frame_sync(reader, None) {
        let start = pos + distance;
        reader.seek(SeekFrom::Start(start))?;
        let header = read_u32_be(reader)?;
        if let Some(len) = mpeg_frame_len(header) {
            match compare_next(reader, len.saturating_sub(4), header, 0xfffe_0c00) {
                Next::Same => return Ok(Some(start)),
                Next::Unknown => return Ok(None),
                Next::Different => {}
            }
        }
        pos = position(reader)?;
    }
    Ok(None)
}

/// Whether there is a frame that another like it follows. The reader stops at that second one.
fn find_adts_frame<R: Read + Seek>(reader: &mut R) -> Result<bool> {
    let mut pos = position(reader)?;
    while let Ok(Some(distance)) = search_for_frame_sync(reader, None) {
        reader.seek(SeekFrom::Start(pos + distance))?;
        let mut header = [0u8; 7];
        reader.read_exact(&mut header)?;
        if (header[2] >> 2) & 15 == 15 {
            return invalid("file contains an invalid sample frequency index");
        }
        let has_crc = header[1] & 1 == 0;
        if has_crc {
            reader.seek(SeekFrom::Current(2))?;
        }
        let len = u32::from(header[3] & 0b11) << 11
            | u32::from(header[4]) << 3
            | u32::from(header[5]) >> 5;
        let ahead = len.saturating_sub(if has_crc { 9 } else { 7 });
        let first = u32::from_be_bytes([header[0], header[1], header[2], header[3]]);
        match compare_next(reader, ahead, first, 0xffff_ffe0) {
            Next::Same => return Ok(true),
            Next::Unknown => return Ok(false),
            Next::Different => {}
        }
        pos = position(reader)?;
    }
    Ok(false)
}

fn skip_zeros<R: Read + Seek>(reader: &mut R) -> Result<()> {
    while read_u8(reader)? == 0 {}
    reader.seek(SeekFrom::Current(-1))?;
    Ok(())
}

/// Reads a tag and its footer. Like lofty, this forgets the footer of any tag but the first.
fn read_id3v2<R: Read + Seek>(reader: &mut R, found: &mut Option<Id3v2>) -> Result<Header> {
    reader.seek(SeekFrom::Current(-4))?;
    let header = Header::parse(reader)?;
    let tag = parse_id3v2(reader, header)?;
    match found {
        Some(first) => first.append(tag),
        None => {
            *found = Some(tag);
            if header.footer {
                reader.seek(SeekFrom::Current(10))?;
            }
        }
    }
    Ok(header)
}

pub(crate) fn read_mpeg<R: Read + Seek>(reader: &mut R) -> Result<Vec<Tag>> {
    let mut id3v2: Option<Id3v2> = None;
    let mut ape = false;

    skip_zeros(reader)?;
    let mut magic = [0u8; 4];
    while reader.read_exact(&mut magic).is_ok() {
        if magic.starts_with(b"ID3") {
            read_id3v2(reader, &mut id3v2)?;
        } else if &magic == b"APET" {
            reader.read_exact(&mut magic)?;
            if &magic != b"AGEX" {
                return invalid("no APE tag");
            }
            let header = ape::read_header(reader, false)?;
            ape::read_items(reader, header)?;
            ape = true;
        } else {
            reader.seek(SeekFrom::Current(-4))?;
            let Some(first_frame) = find_mpeg_frame(reader)? else {
                break;
            };
            if id3v2.is_none() && first_frame > 0 {
                reader.seek(SeekFrom::Start(0))?;
                let window = first_frame.min(MAX_JUNK_BYTES);
                if let Some(header) = id3::find_id3v2_header_in_junk(reader, window)? {
                    let content = read_vec(reader, header.size as usize)?;
                    if header.footer {
                        reader.seek(SeekFrom::Current(10))?;
                    }
                    id3v2 = Some(parse_id3v2(&mut content.as_slice(), header)?);
                }
            }
            break;
        }
    }

    let id3v1 = id3::find_id3v1(reader)?;
    id3::skip_lyrics3v2(reader)?;
    if let Some(header) = ape::read_tag_that_ends_here(reader)? {
        ape::check_start(reader, header)?;
        ape = true;
    }

    let mut tags = Vec::new();
    if let Some(tag) = id3v2 {
        tags.push(tag.into_tag());
    }
    if id3v1 {
        tags.push(Tag::new(TagType::Id3v1));
    }
    if ape {
        tags.push(Tag::new(TagType::Ape));
    }
    Ok(tags)
}

pub(crate) fn read_aac<R: Read + Seek>(reader: &mut R) -> Result<Vec<Tag>> {
    let mut id3v2: Option<Id3v2> = None;

    skip_zeros(reader)?;
    let mut left = stream_len(reader)?;
    let mut magic = [0u8; 4];
    while reader.read_exact(&mut magic).is_ok() {
        if magic.starts_with(b"ID3") {
            let is_first = id3v2.is_none();
            let header = read_id3v2(reader, &mut id3v2)?;
            let footer = if is_first && header.footer { 10 } else { 0 };
            match left.checked_sub(u64::from(header.size) + footer) {
                Some(rest) => left = rest,
                None => return invalid("ID3v2 tag has a bad size"),
            }
        } else {
            reader.seek(SeekFrom::Current(-4))?;
            if find_adts_frame(reader)? {
                break;
            }
        }
    }

    let id3v1 = id3::find_id3v1(reader)?;
    if id3v1 && left < 128 {
        return invalid("ID3v1 tag has a bad size");
    }

    let mut tags = Vec::new();
    if let Some(tag) = id3v2 {
        tags.push(tag.into_tag());
    }
    if id3v1 {
        tags.push(Tag::new(TagType::Id3v1));
    }
    Ok(tags)
}
