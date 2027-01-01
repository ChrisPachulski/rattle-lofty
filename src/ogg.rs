//! Ogg pages, and the Vorbis comments that FLAC has too.

use std::io::{Read, Seek};

use crate::error::{Result, invalid};
use crate::file::FileType;
use crate::picture::{MimeType, Picture, PictureType};
use crate::tag::{Tag, TagType};
use crate::util::{base64_decode, read_u8, read_u32_le, read_vec};

/// The lengths of a page's segments.
fn read_page_header<R: Read>(reader: &mut R) -> Result<Vec<u8>> {
    let mut header = [0u8; 26];
    reader.read_exact(&mut header[..4])?;
    if &header[..4] != b"OggS" {
        return invalid("page is missing a magic signature");
    }
    reader.read_exact(&mut header[4..5])?;
    if header[4] != 0 {
        return invalid("page has an unknown version");
    }
    reader.read_exact(&mut header[5..])?;
    let count = read_u8(reader)?;
    if count < 1 {
        return invalid("page has a segment count < 1");
    }
    read_vec(reader, usize::from(count))
}

/// The first `count` packets.
fn read_packets<R: Read>(reader: &mut R, count: usize) -> Result<Vec<Vec<u8>>> {
    let mut packets = Vec::new();
    let mut packet = Vec::new();
    // Pages end where one cannot be read, but a page that starts has to be whole.
    while let Ok(segments) = read_page_header(reader) {
        let mut pending = 0usize;
        for (at, len) in segments.iter().enumerate() {
            pending += usize::from(*len);
            if *len == 255 {
                continue;
            }
            packet.append(&mut read_vec(reader, pending)?);
            pending = 0;
            packets.push(std::mem::take(&mut packet));
            if packets.len() == count {
                let rest: usize = segments[at + 1..].iter().map(|len| usize::from(*len)).sum();
                read_vec(reader, rest)?;
                return Ok(packets);
            }
        }
        packet.append(&mut read_vec(reader, pending)?);
    }
    invalid("too few packets")
}

pub(crate) fn read<R: Read + Seek>(reader: &mut R, file_type: FileType) -> Result<Vec<Tag>> {
    let (count, identification, comment): (usize, &[u8], &[u8]) = match file_type {
        FileType::Opus => (2, b"OpusHead", b"OpusTags"),
        FileType::Speex => (2, b"Speex   ", b""),
        _ => (3, b"\x01vorbis", b"\x03vorbis"),
    };
    let packets = read_packets(reader, count)?;
    if !packets[0].starts_with(identification) || !packets[1].starts_with(comment) {
        return invalid("file missing magic signature");
    }
    let pictures = read_comments(&packets[1][comment.len()..])?;
    Ok(vec![Tag::with_pictures(TagType::VorbisComments, pictures)])
}

/// Checks a block of Vorbis comments and gives the pictures in it.
pub(crate) fn read_comments(data: &[u8]) -> Result<Vec<Picture>> {
    let mut reader = data;
    let mut left = data.len() as u64;

    let vendor_len = read_u32_le(&mut reader)?;
    if u64::from(vendor_len) > left {
        return invalid("vendor string has a bad size");
    }
    // Anything goes in the vendor string: lofty takes what is not UTF-8 for Latin-1.
    read_vec(&mut reader, vendor_len as usize)?;
    left -= u64::from(vendor_len);

    let count = read_u32_le(&mut reader)?;
    if u64::from(count) > left >> 2 {
        return invalid("too many comments");
    }
    let mut pictures = Vec::new();
    for _ in 0..count {
        let len = read_u32_le(&mut reader)?;
        if u64::from(len) > left {
            return invalid("comment has a bad size");
        }
        let comment = read_vec(&mut reader, len as usize)?;
        left -= u64::from(len);

        let Some(at) = comment.iter().position(|b| *b == b'=') else {
            continue;
        };
        let (key, value) = (&comment[..at], &comment[at + 1..]);
        if key.eq_ignore_ascii_case(b"METADATA_BLOCK_PICTURE") {
            if let Ok(picture) = Picture::from_flac_base64(value) {
                pictures.push(picture);
            }
        } else if key.eq_ignore_ascii_case(b"COVERART") {
            // What came before METADATA_BLOCK_PICTURE: the image alone.
            if let Some(image) = base64_decode(value) {
                if image.len() < 8 {
                    // lofty panics here. This is an error instead.
                    return invalid("cover art is too short");
                }
                let mime_type = Picture::mimetype_from_bin(image.as_slice())
                    .unwrap_or(MimeType::Unknown("image/".to_owned()));
                pictures.push(Picture {
                    pic_type: PictureType::Other,
                    mime_type: Some(mime_type),
                    description: None,
                    data: image,
                });
            }
        }
    }
    Ok(pictures)
}
