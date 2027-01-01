//! Working out what a file is, and reading it.

use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use crate::config::{MAX_JUNK_BYTES, ParseOptions};
use crate::error::{Result, invalid};
use crate::file::{FileType, Guess, TaggedFile};
use crate::mpeg::search_for_frame_sync;
use crate::util::{position, read_up_to};
use crate::{ape, flac, iff, mp4, mpeg, ogg};

/// A file whose type may be known.
pub struct Probe<R> {
    inner: R,
    file_type: Option<FileType>,
}

impl Probe<BufReader<File>> {
    /// Opens a file and takes its type from its extension.
    pub fn open<P: AsRef<Path>>(path: P) -> Result<Probe<BufReader<File>>> {
        let path = path.as_ref();
        let file_type = FileType::from_path(path);
        Ok(Probe { inner: BufReader::new(File::open(path)?), file_type })
    }
}

impl<R: Read + Seek> Probe<R> {
    pub fn new(reader: R) -> Probe<R> {
        Probe { inner: reader, file_type: None }
    }

    pub fn with_file_type(reader: R, file_type: FileType) -> Probe<R> {
        Probe { inner: reader, file_type: Some(file_type) }
    }

    pub fn options(self, _options: ParseOptions) -> Probe<R> {
        self
    }

    pub fn file_type(&self) -> Option<FileType> {
        self.file_type
    }

    /// Looks at the content for the type, and keeps the one there was if that does not tell.
    pub fn guess_file_type(mut self) -> io::Result<Probe<R>> {
        let start = position(&mut self.inner)?;
        let guessed = self.guess(start)?;
        self.inner.seek(SeekFrom::Start(start))?;
        if guessed.is_some() {
            self.file_type = guessed;
        }
        Ok(self)
    }

    fn guess(&mut self, start: u64) -> io::Result<Option<FileType>> {
        let mut buf = [0u8; 36];
        let len = read_up_to(&mut self.inner, &mut buf)?;
        self.inner.seek(SeekFrom::Start(start))?;
        match FileType::guess(&buf[..len]) {
            None => Ok(None),
            Some(Guess::Determined(file_type)) => Ok(Some(file_type)),
            Some(Guess::AfterId3(size)) => {
                let after = self.inner.seek(SeekFrom::Current(i64::from(size) + 10))?;
                let mut magic = [0u8; 4];
                read_up_to(&mut self.inner, &mut magic)?;
                self.inner.seek(SeekFrom::Start(after))?;
                if magic.starts_with(b"MAC") {
                    Ok(Some(FileType::Ape))
                } else if &magic == b"fLaC" {
                    Ok(Some(FileType::Flac))
                } else if &magic == b"MPCK" || magic.starts_with(b"MP+") {
                    Ok(Some(FileType::Mpc))
                } else {
                    self.guess_from_frames()
                }
            }
            Some(Guess::AfterJunk) => self.guess_from_frames(),
        }
    }

    fn guess_from_frames(&mut self) -> io::Result<Option<FileType>> {
        if search_for_frame_sync(&mut self.inner, Some(MAX_JUNK_BYTES))?.is_none() {
            return Ok(None);
        }
        self.inner.seek(SeekFrom::Current(-1))?;
        let mut second = [0u8; 1];
        self.inner.read_exact(&mut second)?;
        Ok(Some(FileType::from_frame_sync(second[0])))
    }

    /// Reads the tags.
    pub fn read(mut self) -> Result<TaggedFile> {
        let Some(file_type) = self.file_type else {
            return invalid("unknown file type");
        };
        let reader = &mut self.inner;
        let tags = match file_type {
            FileType::Aac => mpeg::read_aac(reader)?,
            FileType::Aiff => iff::read_aiff(reader)?,
            FileType::Ape => ape::read_ape(reader)?,
            FileType::Flac => flac::read(reader)?,
            FileType::Mpeg => mpeg::read_mpeg(reader)?,
            FileType::Mp4 => mp4::read(reader)?,
            FileType::Mpc => ape::read_musepack(reader)?,
            FileType::Opus | FileType::Vorbis | FileType::Speex => ogg::read(reader, file_type)?,
            FileType::Wav => iff::read_wav(reader)?,
            FileType::WavPack => ape::read_wavpack(reader)?,
        };
        Ok(TaggedFile { file_type, tags })
    }
}

/// Reads a file whose extension tells its type.
pub fn read_from_path<P: AsRef<Path>>(path: P) -> Result<TaggedFile> {
    Probe::open(path)?.read()
}
