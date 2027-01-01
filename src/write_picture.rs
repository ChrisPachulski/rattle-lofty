//! Making a FLAC picture block.

use std::io::{Cursor, Read, Seek, SeekFrom};

use crate::error::{Result, invalid};
use crate::picture::Picture;
use crate::util::{read_u8, read_u16_be, read_u32_be};

pub(crate) fn as_flac_bytes(picture: &Picture) -> Vec<u8> {
    let information = PictureInformation::from_picture(picture);
    let mut out = Vec::new();
    out.extend_from_slice(&u32::from(picture.pic_type.as_u8()).to_be_bytes());
    let mime = match &picture.mime_type {
        Some(mime) => mime.as_str(),
        None => "",
    };
    out.extend_from_slice(&(mime.len() as u32).to_be_bytes());
    out.extend_from_slice(mime.as_bytes());
    let description = picture.description().unwrap_or("");
    out.extend_from_slice(&(description.len() as u32).to_be_bytes());
    out.extend_from_slice(description.as_bytes());
    out.extend_from_slice(&information.width.to_be_bytes());
    out.extend_from_slice(&information.height.to_be_bytes());
    out.extend_from_slice(&information.color_depth.to_be_bytes());
    out.extend_from_slice(&information.num_colors.to_be_bytes());
    out.extend_from_slice(&(picture.data.len() as u32).to_be_bytes());
    out.extend_from_slice(picture.data.as_slice());
    out
}

/// What a FLAC picture block says of its image; zeros where the image does not tell.
#[derive(Clone, Copy, Default)]
struct PictureInformation {
    width: u32,
    height: u32,
    color_depth: u32,
    num_colors: u32,
}

impl PictureInformation {
    fn from_picture(picture: &Picture) -> PictureInformation {
        let data = picture.data.as_slice();
        if data.len() < 8 {
            return PictureInformation::default();
        }
        let read = if data.starts_with(b"\x89PNG") {
            PictureInformation::from_png(data)
        } else if data.starts_with(b"\xff\xd8\xff") {
            PictureInformation::from_jpeg(data)
        } else {
            return PictureInformation::default();
        };
        read.unwrap_or_default()
    }

    fn from_png(data: &[u8]) -> Result<PictureInformation> {
        let mut reader = Cursor::new(data);
        let mut signature = [0u8; 8];
        reader.read_exact(&mut signature)?;
        let mut header = [0u8; 8];
        reader.read_exact(&mut header)?;
        if signature != *b"\x89PNG\r\n\x1a\n" || !header.ends_with(b"IHDR") {
            return invalid("not a PNG");
        }
        let width = read_u32_be(&mut reader)?;
        let height = read_u32_be(&mut reader)?;
        let mut color_depth = u32::from(read_u8(&mut reader)?);
        let color_type = read_u8(&mut reader)?;
        match color_type {
            2 => color_depth *= 3,
            4 | 6 => color_depth *= 4,
            _ => {}
        }
        let mut num_colors = 0;
        if color_type == 3 {
            // The compression, filter and interlace methods, and the checksum.
            reader.seek(SeekFrom::Current(7))?;
            loop {
                let mut kind = [0u8; 4];
                let size = read_u32_be(&mut reader);
                let read = reader.read_exact(&mut kind);
                let (Ok(size), Ok(())) = (size, read) else {
                    break;
                };
                if &kind == b"PLTE" {
                    num_colors = size / 3;
                    break;
                }
                let Some(skipped) = size.checked_add(4) else {
                    break;
                };
                reader.seek(SeekFrom::Current(i64::from(skipped)))?;
            }
        }
        Ok(PictureInformation { width, height, color_depth, num_colors })
    }

    fn from_jpeg(data: &[u8]) -> Result<PictureInformation> {
        let mut reader = Cursor::new(data);
        reader.seek(SeekFrom::Start(4))?;
        let Some(len) = read_u16_be(&mut reader)?.checked_sub(2) else {
            return invalid("not a JPEG");
        };
        reader.seek(SeekFrom::Current(i64::from(len)))?;
        while let Ok(0xff) = read_u8(&mut reader) {
            let marker = read_u8(&mut reader)?;
            let len = read_u16_be(&mut reader)?;
            if marker == 0xda {
                break;
            }
            if marker == 0xc0 || marker == 0xc2 {
                let precision = read_u8(&mut reader)?;
                let height = u32::from(read_u16_be(&mut reader)?);
                let width = u32::from(read_u16_be(&mut reader)?);
                let components = read_u8(&mut reader)?;
                return Ok(PictureInformation {
                    width,
                    height,
                    color_depth: u32::from(precision.wrapping_mul(components)),
                    num_colors: 0,
                });
            }
            reader.seek(SeekFrom::Current(i64::from(len.wrapping_sub(2))))?;
        }
        invalid("JPEG has no frame")
    }
}
