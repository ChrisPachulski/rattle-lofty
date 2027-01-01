// Written by twins.pl from src/picture.rt: change that one.
//! Pictures, and the FLAC picture block.

use std::fmt;

use crate::error::{Result, invalid};
use crate::read::bytes::{part, rest, same_letters, starts_with, u32_be};
use crate::read::text::utf8_decode;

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
        let name = mime_type.as_bytes();
        if same_letters(name, b"image/jpeg") || same_letters(name, b"image/jpg") {
            MimeType::Jpeg
        } else if same_letters(name, b"image/png") {
            MimeType::Png
        } else if same_letters(name, b"image/tiff") {
            MimeType::Tiff
        } else if same_letters(name, b"image/bmp") {
            MimeType::Bmp
        } else if same_letters(name, b"image/gif") {
            MimeType::Gif
        } else {
            MimeType::Unknown(String::from(mime_type))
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

    /// A picture of this type. What starts like no known image is called `unknown`.
    pub(crate) fn from_image(pic_type: PictureType, data: Vec<u8>, unknown: &str) -> Picture {
        let mime_type = match Picture::mimetype_from_bin(data.as_slice()) {
            Some(mime_type) => mime_type,
            None => MimeType::Unknown(String::from(unknown)),
        };
        Picture { pic_type, mime_type: Some(mime_type), description: None, data }
    }

    /// A FLAC picture block: a type, the MIME type and a description, each with its length before it, then the
    /// width, height, colour depth and number of colours, and the data.
    pub(crate) fn from_flac_bytes(content: &[u8]) -> Result<Picture> {
        if content.len() < 32 {
            return invalid("not enough data for a picture");
        }
        let (Some(pic_type), Some(mime_len)) = (u32_be(content, 0), u32_be(content, 4)) else {
            return invalid("not enough data for a picture");
        };
        let after = rest(content, 8);
        if mime_len as usize > after.len() {
            return invalid("picture block has a bad size");
        }
        let mime_type = utf8_decode(part(after, 0, mime_len as usize))?;
        let after = rest(after, mime_len as usize);

        let Some(len) = u32_be(after, 0) else {
            return invalid("failed to fill whole buffer");
        };
        let mut after = rest(after, 4);
        let mut description = None;
        if len > 0 && (len as usize) < after.len() {
            if let Ok(text) = utf8_decode(part(after, 0, len as usize)) {
                description = Some(text);
            }
            after = rest(after, len as usize);
        }

        let Some(len) = u32_be(after, 16) else {
            return invalid("failed to fill whole buffer");
        };
        let after = rest(after, 20);
        if len as usize > after.len() {
            return invalid("picture block has a bad size");
        }
        Ok(Picture {
            pic_type: PictureType::from_u8(pic_type as u8),
            mime_type: if mime_type.is_empty() { None } else { Some(MimeType::from_str(mime_type.as_str())) },
            description,
            data: part(after, 0, len as usize).to_vec(),
        })
    }

    /// The type of the image that starts with these bytes.
    pub(crate) fn mimetype_from_bin(bytes: &[u8]) -> Option<MimeType> {
        if starts_with(bytes, b"\x89PNG\r\n\x1a\n") {
            Some(MimeType::Png)
        } else if starts_with(bytes, b"\xff\xd8") {
            Some(MimeType::Jpeg)
        } else if starts_with(bytes, b"GIF87a") || starts_with(bytes, b"GIF89a") {
            Some(MimeType::Gif)
        } else if starts_with(bytes, b"BM") {
            Some(MimeType::Bmp)
        } else if starts_with(bytes, b"II*\0") || starts_with(bytes, b"MM\0*") {
            Some(MimeType::Tiff)
        } else {
            None
        }
    }
}
