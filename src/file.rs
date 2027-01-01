//! Files and the formats they can have.

use std::path::Path;

use crate::properties::FileProperties;
use crate::tag::{Tag, TagType};
use crate::read::bytes::unsynch;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileType {
    Aac,
    Aiff,
    Ape,
    Flac,
    Mpeg,
    Mp4,
    Mpc,
    Opus,
    Vorbis,
    Speex,
    Wav,
    WavPack,
}

/// What the first 36 bytes of a file say of its type.
pub(crate) enum Guess {
    Determined(FileType),
    /// It starts with an ID3v2 tag of this size.
    AfterId3(u32),
    AfterJunk,
}

impl FileType {
    pub fn primary_tag_type(&self) -> TagType {
        match self {
            FileType::Aac | FileType::Aiff | FileType::Mpeg | FileType::Wav => TagType::Id3v2,
            FileType::Ape | FileType::Mpc | FileType::WavPack => TagType::Ape,
            FileType::Flac | FileType::Opus | FileType::Vorbis | FileType::Speex => {
                TagType::VorbisComments
            }
            FileType::Mp4 => TagType::Mp4Ilst,
        }
    }

    pub fn from_path(path: &Path) -> Option<FileType> {
        let extension = path.extension()?.to_str()?.to_ascii_lowercase();
        match extension.as_str() {
            "aac" => Some(FileType::Aac),
            "ape" => Some(FileType::Ape),
            "aiff" | "aif" | "afc" | "aifc" => Some(FileType::Aiff),
            "mp3" | "mp2" | "mp1" => Some(FileType::Mpeg),
            "wav" | "wave" => Some(FileType::Wav),
            "wv" => Some(FileType::WavPack),
            "opus" => Some(FileType::Opus),
            "flac" => Some(FileType::Flac),
            "ogg" => Some(FileType::Vorbis),
            "mp4" | "m4a" | "m4b" | "m4p" | "m4r" | "m4v" | "3gp" => Some(FileType::Mp4),
            "mpc" | "mp+" | "mpp" => Some(FileType::Mpc),
            "spx" => Some(FileType::Speex),
            _ => None,
        }
    }

    pub(crate) fn guess(buf: &[u8]) -> Option<Guess> {
        if buf.is_empty() {
            return None;
        }
        if let Some(file_type) = FileType::from_magic(buf) {
            return Some(Guess::Determined(file_type));
        }
        if buf.len() >= 10 && buf.starts_with(b"ID3") {
            let size = u32::from_be_bytes([buf[6], buf[7], buf[8], buf[9]]);
            return Some(Guess::AfterId3(unsynch(size)));
        }
        Some(Guess::AfterJunk)
    }

    /// Follows lofty in looking at the first byte alone to choose what else to look at.
    fn from_magic(buf: &[u8]) -> Option<FileType> {
        let has = |at: usize, magic: &[u8]| buf.len() >= at + magic.len() && buf[at..].starts_with(magic);
        if has(0, b"MAC") {
            return Some(FileType::Ape);
        }
        if buf[0] == 0xff && buf.len() >= 2 && buf[1] >> 5 == 0b111 {
            return Some(FileType::from_frame_sync(buf[1]));
        }
        if buf.len() >= 12 && has(0, b"FORM") {
            return if has(8, b"AIFF") || has(8, b"AIFC") { Some(FileType::Aiff) } else { None };
        }
        if buf.len() >= 36 && has(0, b"OggS") {
            return if has(29, b"vorbis") {
                Some(FileType::Vorbis)
            } else if has(28, b"OpusHead") {
                Some(FileType::Opus)
            } else if has(28, b"Speex   ") {
                Some(FileType::Speex)
            } else {
                None
            };
        }
        if has(0, b"fLaC") {
            return Some(FileType::Flac);
        }
        if buf.len() >= 12 && has(0, b"RIFF") {
            return if has(8, b"WAVE") { Some(FileType::Wav) } else { None };
        }
        if has(0, b"wvpk") {
            return Some(FileType::WavPack);
        }
        if has(4, b"ftyp") {
            return Some(FileType::Mp4);
        }
        if has(0, b"MPCK") || has(0, b"MP+") {
            return Some(FileType::Mpc);
        }
        None
    }

    /// ADTS and MPEG audio start alike; ADTS has a layer of zero, which MPEG reserves.
    pub(crate) fn from_frame_sync(second: u8) -> FileType {
        if second & 0b1_0000 > 0 && second & 0b110 == 0 { FileType::Aac } else { FileType::Mpeg }
    }
}

/// A file that was read.
pub struct TaggedFile {
    pub(crate) file_type: FileType,
    pub(crate) tags: Vec<Tag>,
    pub(crate) properties: FileProperties,
}

pub trait AudioFile {
    /// The duration, the bitrates and the like.
    fn properties(&self) -> &FileProperties;
}

impl AudioFile for TaggedFile {
    fn properties(&self) -> &FileProperties {
        &self.properties
    }
}

pub trait TaggedFileExt {
    fn file_type(&self) -> FileType;

    /// Every tag in the file.
    fn tags(&self) -> &[Tag];

    /// The first tag of this type.
    fn tag(&self, tag_type: TagType) -> Option<&Tag> {
        self.tags().iter().find(|tag| tag.tag_type() == tag_type)
    }

    /// The tag of the type that files of this format should have.
    fn primary_tag(&self) -> Option<&Tag> {
        self.tag(self.primary_tag_type())
    }

    fn first_tag(&self) -> Option<&Tag> {
        self.tags().first()
    }

    /// The type of tag that files of this format should have.
    fn primary_tag_type(&self) -> TagType {
        self.file_type().primary_tag_type()
    }
}

impl TaggedFileExt for TaggedFile {
    fn file_type(&self) -> FileType {
        self.file_type
    }

    fn tags(&self) -> &[Tag] {
        self.tags.as_slice()
    }
}
