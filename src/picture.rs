//! Pictures and the FLAC picture block.

use std::fmt;
use std::io::{Cursor, Read, Seek, SeekFrom};

use crate::error::{Result, invalid};
use crate::text::utf8_decode_str;
use crate::util::{base64_decode, read_u8, read_u16_be, read_u32_be, read_vec};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum MimeType {
    Png,
    Jpeg,
    Tiff,
    Bmp,
    Gif,
    Unknown(String),
}

impl MimeType {
    pub fn from_str(mime_type: &str) -> MimeType {
        match mime_type.to_lowercase().as_str() {
            "image/jpeg" | "image/jpg" => MimeType::Jpeg,
            "image/png" => MimeType::Png,
            "image/tiff" => MimeType::Tiff,
            "image/bmp" => MimeType::Bmp,
            "image/gif" => MimeType::Gif,
            _ => MimeType::Unknown(mime_type.to_owned()),
        }
    }

    pub fn as_str(&self) -> &str {
        match self {
            MimeType::Jpeg => "image/jpeg",
            MimeType::Png => "image/png",
            MimeType::Tiff => "image/tiff",
            MimeType::Bmp => "image/bmp",
            MimeType::Gif => "image/gif",
            MimeType::Unknown(unknown) => unknown.as_str(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PictureType {
    Other,
    Icon,
    OtherIcon,
    CoverFront,
    CoverBack,
    Leaflet,
    Media,
    LeadArtist,
    Artist,
    Conductor,
    Band,
    Composer,
    Lyricist,
    RecordingLocation,
    DuringRecording,
    DuringPerformance,
    ScreenCapture,
    BrightFish,
    Illustration,
    BandLogo,
    PublisherLogo,
    Undefined(u8),
}

impl PictureType {
    pub fn as_u8(&self) -> u8 {
        match self {
            PictureType::Other => 0,
            PictureType::Icon => 1,
            PictureType::OtherIcon => 2,
            PictureType::CoverFront => 3,
            PictureType::CoverBack => 4,
            PictureType::Leaflet => 5,
            PictureType::Media => 6,
            PictureType::LeadArtist => 7,
            PictureType::Artist => 8,
            PictureType::Conductor => 9,
            PictureType::Band => 10,
            PictureType::Composer => 11,
            PictureType::Lyricist => 12,
            PictureType::RecordingLocation => 13,
            PictureType::DuringRecording => 14,
            PictureType::DuringPerformance => 15,
            PictureType::ScreenCapture => 16,
            PictureType::BrightFish => 17,
            PictureType::Illustration => 18,
            PictureType::BandLogo => 19,
            PictureType::PublisherLogo => 20,
            PictureType::Undefined(i) => *i,
        }
    }

    pub fn from_u8(byte: u8) -> PictureType {
        match byte {
            0 => PictureType::Other,
            1 => PictureType::Icon,
            2 => PictureType::OtherIcon,
            3 => PictureType::CoverFront,
            4 => PictureType::CoverBack,
            5 => PictureType::Leaflet,
            6 => PictureType::Media,
            7 => PictureType::LeadArtist,
            8 => PictureType::Artist,
            9 => PictureType::Conductor,
            10 => PictureType::Band,
            11 => PictureType::Composer,
            12 => PictureType::Lyricist,
            13 => PictureType::RecordingLocation,
            14 => PictureType::DuringRecording,
            15 => PictureType::DuringPerformance,
            16 => PictureType::ScreenCapture,
            17 => PictureType::BrightFish,
            18 => PictureType::Illustration,
            19 => PictureType::BandLogo,
            20 => PictureType::PublisherLogo,
            i => PictureType::Undefined(i),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Picture {
    pub(crate) pic_type: PictureType,
    pub(crate) mime_type: Option<MimeType>,
    pub(crate) description: Option<String>,
    pub(crate) data: Vec<u8>,
}

impl fmt::Debug for Picture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Picture")
            .field("pic_type", &self.pic_type)
            .field("mime_type", &self.mime_type)
            .field("description", &self.description)
            .field("data", &format!("<{} bytes>", self.data.len()))
            .finish()
    }
}

/// Built by [`Picture::unchecked`].
pub struct PictureBuilder {
    picture: Picture,
}

impl PictureBuilder {
    pub fn pic_type(mut self, pic_type: PictureType) -> PictureBuilder {
        self.picture.pic_type = pic_type;
        self
    }

    pub fn mime_type(mut self, mime_type: MimeType) -> PictureBuilder {
        self.picture.mime_type = Some(mime_type);
        self
    }

    pub fn build(self) -> Picture {
        self.picture
    }
}

impl Picture {
    /// Starts a picture of type `Other` from data that nothing looks at.
    pub fn unchecked(data: Vec<u8>) -> PictureBuilder {
        PictureBuilder {
            picture: Picture {
                pic_type: PictureType::Other,
                mime_type: None,
                description: None,
                data,
            },
        }
    }

    pub fn pic_type(&self) -> PictureType {
        self.pic_type
    }

    pub fn mime_type(&self) -> Option<&MimeType> {
        self.mime_type.as_ref()
    }

    pub fn description(&self) -> Option<&str> {
        match &self.description {
            Some(text) => Some(text.as_str()),
            None => None,
        }
    }

    pub fn data(&self) -> &[u8] {
        self.data.as_slice()
    }

    /// A FLAC picture block.
    pub(crate) fn from_flac_bytes(content: &[u8]) -> Result<Picture> {
        let mut size = content.len();
        let mut reader = Cursor::new(content);
        if size < 32 {
            return invalid("not enough data for a picture");
        }
        let pic_type = read_u32_be(&mut reader)?;
        size -= 4;

        let mime_len = read_u32_be(&mut reader)? as usize;
        size -= 4;
        if mime_len > size {
            return invalid("picture block has a bad size");
        }
        let mime_type_str = utf8_decode_str(&content[8..8 + mime_len])?;
        size -= mime_len;
        reader.seek(SeekFrom::Current(mime_len as i64))?;

        let desc_len = read_u32_be(&mut reader)? as usize;
        size -= 4;
        let mut description = None;
        if desc_len > 0 && desc_len < size {
            let pos = 12 + mime_len;
            if let Ok(text) = utf8_decode_str(&content[pos..pos + desc_len]) {
                description = Some(text.to_owned());
            }
            size -= desc_len;
            reader.seek(SeekFrom::Current(desc_len as i64))?;
        }

        // Width, height, colour depth and number of colours.
        let mut information = [0u8; 16];
        reader.read_exact(&mut information)?;
        let data_len = read_u32_be(&mut reader)? as usize;
        size -= 20;
        if data_len > size {
            return invalid("picture block has a bad size");
        }
        let data = read_vec(&mut reader, data_len)?;

        let mime_type = if mime_type_str.is_empty() {
            None
        } else {
            Some(MimeType::from_str(mime_type_str))
        };
        Ok(Picture {
            pic_type: PictureType::from_u8(pic_type as u8),
            mime_type,
            description,
            data,
        })
    }

    /// A `METADATA_BLOCK_PICTURE` comment.
    pub(crate) fn from_flac_base64(text: &[u8]) -> Result<Picture> {
        match base64_decode(text) {
            Some(data) => Picture::from_flac_bytes(data.as_slice()),
            None => invalid("picture is not Base64"),
        }
    }

    pub(crate) fn as_flac_bytes(&self) -> Vec<u8> {
        let information = PictureInformation::from_picture(self);
        let mut out = Vec::new();
        out.extend_from_slice(&u32::from(self.pic_type.as_u8()).to_be_bytes());
        let mime = match &self.mime_type {
            Some(mime) => mime.as_str(),
            None => "",
        };
        out.extend_from_slice(&(mime.len() as u32).to_be_bytes());
        out.extend_from_slice(mime.as_bytes());
        let description = self.description().unwrap_or("");
        out.extend_from_slice(&(description.len() as u32).to_be_bytes());
        out.extend_from_slice(description.as_bytes());
        out.extend_from_slice(&information.width.to_be_bytes());
        out.extend_from_slice(&information.height.to_be_bytes());
        out.extend_from_slice(&information.color_depth.to_be_bytes());
        out.extend_from_slice(&information.num_colors.to_be_bytes());
        out.extend_from_slice(&(self.data.len() as u32).to_be_bytes());
        out.extend_from_slice(self.data.as_slice());
        out
    }

    /// The type of the image that starts with these eight or more bytes.
    pub(crate) fn mimetype_from_bin(bytes: &[u8]) -> Option<MimeType> {
        if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            Some(MimeType::Png)
        } else if bytes.starts_with(b"\xff\xd8") {
            Some(MimeType::Jpeg)
        } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
            Some(MimeType::Gif)
        } else if bytes.starts_with(b"BM") {
            Some(MimeType::Bmp)
        } else if bytes.starts_with(b"II*\0") || bytes.starts_with(b"MM\0*") {
            Some(MimeType::Tiff)
        } else {
            None
        }
    }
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
