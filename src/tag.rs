//! The tag of any format, as far as this crate reads it: its pictures.

use std::path::Path;

use crate::config::WriteOptions;
use crate::error::Result;
use crate::picture::Picture;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TagType {
    Ape,
    Id3v1,
    Id3v2,
    Mp4Ilst,
    VorbisComments,
    RiffInfo,
    AiffText,
}

/// A tag and its pictures.
///
/// Its text items are checked as lofty checks them, since a bad one can make a whole file unreadable,
/// and are then dropped: a tag here has only pictures.
#[derive(Debug, Clone)]
pub struct Tag {
    tag_type: TagType,
    pictures: Vec<Picture>,
}

impl Tag {
    pub fn new(tag_type: TagType) -> Tag {
        Tag { tag_type, pictures: Vec::new() }
    }

    pub(crate) fn with_pictures(tag_type: TagType, pictures: Vec<Picture>) -> Tag {
        Tag { tag_type, pictures }
    }

    pub fn tag_type(&self) -> TagType {
        self.tag_type
    }

    pub fn pictures(&self) -> &[Picture] {
        self.pictures.as_slice()
    }

    pub fn push_picture(&mut self, picture: Picture) {
        self.pictures.push(picture);
    }
}

pub trait TagExt {
    /// Puts this tag in the file in place of the one of its type that is there.
    fn save_to_path<P: AsRef<Path>>(&self, path: P, write_options: WriteOptions) -> Result<()>;

    /// The same for a file that is in memory. It is not changed if this fails.
    fn save_to(&self, file: &mut Vec<u8>, write_options: WriteOptions) -> Result<()>;
}

impl TagExt for Tag {
    fn save_to_path<P: AsRef<Path>>(&self, path: P, write_options: WriteOptions) -> Result<()> {
        let path = path.as_ref();
        let mut file = std::fs::read(path)?;
        self.save_to(&mut file, write_options)?;
        std::fs::write(path, file.as_slice())?;
        Ok(())
    }

    fn save_to(&self, file: &mut Vec<u8>, _write_options: WriteOptions) -> Result<()> {
        crate::write::save(self, file)
    }
}
