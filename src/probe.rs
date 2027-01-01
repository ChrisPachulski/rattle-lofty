//! Working out what a file is, and reading it.

use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use rattle_flate2::read::ZlibDecoder;

use crate::config::{MAX_JUNK_BYTES, ParseOptions};
use crate::error::{LoftyError, Result, invalid};
use crate::file::{FileType, Guess, TaggedFile};
use crate::read;
use crate::read::stream::{Input, Source};
use crate::util::{position, read_up_to, stream_len};

/// A file whose type may be known.
pub struct Probe<R> {
    inner: R,
    file_type: Option<FileType>,
    options: ParseOptions,
}

impl Probe<BufReader<File>> {
    /// Opens a file and takes its type from its extension.
    pub fn open<P: AsRef<Path>>(path: P) -> Result<Probe<BufReader<File>>> {
        let path = path.as_ref();
        let file_type = FileType::from_path(path);
        Ok(Probe { inner: BufReader::new(File::open(path)?), file_type, options: ParseOptions::new() })
    }
}

impl<R: Read + Seek> Probe<R> {
    pub fn new(reader: R) -> Probe<R> {
        Probe { inner: reader, file_type: None, options: ParseOptions::new() }
    }

    pub fn with_file_type(reader: R, file_type: FileType) -> Probe<R> {
        Probe { inner: reader, file_type: Some(file_type), options: ParseOptions::new() }
    }

    pub fn options(mut self, options: ParseOptions) -> Probe<R> {
        self.options = options;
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
        // A frame starts with 11 set bits.
        let mut junk = vec![0u8; MAX_JUNK_BYTES as usize];
        let len = read_up_to(&mut self.inner, &mut junk)?;
        for pair in junk[..len].windows(2) {
            if pair[0] == 0xff && pair[1] >> 5 == 0b111 {
                return Ok(Some(FileType::from_frame_sync(pair[1])));
            }
        }
        Ok(None)
    }

    /// Reads the tags and the properties.
    pub fn read(mut self) -> Result<TaggedFile> {
        let Some(file_type) = self.file_type else {
            return invalid("unknown file type");
        };
        let options = self.options;
        let start = position(&mut self.inner)?;
        let len = stream_len(&mut self.inner)?;
        let mut input = Input::new(Reading { inner: self.inner, failed: None }, len);
        input.seek(start);
        let read = match file_type {
            FileType::Aac => read::mpeg::read_aac(&mut input, options),
            FileType::Aiff => read::iff::read_aiff(&mut input, options),
            FileType::Ape => read::ape::read(&mut input, options),
            FileType::Flac => read::flac::read(&mut input, options),
            FileType::Mp4 => read::mp4::read(&mut input, options),
            FileType::Mpc => read::musepack::read(&mut input, options),
            FileType::Mpeg => read::mpeg::read(&mut input, options),
            FileType::Wav => read::iff::read_wav(&mut input, options),
            FileType::WavPack => read::wavpack::read(&mut input, options),
            _ => read::ogg::read(&mut input, file_type, options),
        };
        if let Some(error) = input.source().failed.take() {
            return Err(LoftyError::Io(error));
        }
        let (tags, properties) = read?;
        Ok(TaggedFile { file_type, tags, properties })
    }
}

/// Gives the parsers, which are proved to end and never to panic, the bytes of any reader.
struct Reading<R> {
    inner: R,
    /// The first error, after which nothing is read.
    failed: Option<io::Error>,
}

impl<R: Read + Seek> Source for Reading<R> {
    fn read_at(&mut self, at: u64, out: &mut [u8]) -> usize {
        if self.failed.is_some() {
            return 0;
        }
        let read = match self.inner.seek(SeekFrom::Start(at)) {
            Ok(_) => read_up_to(&mut self.inner, out),
            Err(error) => Err(error),
        };
        match read {
            Ok(count) => count,
            Err(error) => {
                self.failed = Some(error);
                0
            }
        }
    }

    fn loaded(&self) -> &[u8] {
        &[]
    }

    fn inflate(&mut self, data: &[u8]) -> (Vec<u8>, bool) {
        let mut out = Vec::new();
        if ZlibDecoder::new(data).read_to_end(&mut out).is_ok() {
            return (out, true);
        }
        // A long read loses what it decoded before the error. Single bytes don't.
        out.clear();
        let mut decoder = ZlibDecoder::new(data);
        let mut byte = [0u8; 1];
        while let Ok(1) = decoder.read(&mut byte) {
            out.push(byte[0]);
        }
        (out, false)
    }
}

/// Reads a file whose extension tells its type.
pub fn read_from_path<P: AsRef<Path>>(path: P) -> Result<TaggedFile> {
    Probe::open(path)?.read()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(file: &[u8], file_type: FileType) -> Result<TaggedFile> {
        Probe::with_file_type(io::Cursor::new(file), file_type).read()
    }

    /// Chapters may be nested, but only so deep.
    #[test]
    fn chapters_have_a_deepest_level() {
        let synch = |n: usize| [(n >> 21) as u8 & 127, (n >> 14) as u8 & 127, (n >> 7) as u8 & 127, n as u8 & 127];
        for (depth, is_read) in [(32, true), (40, false)] {
            let mut file = b"ID3\x04\0\0".to_vec();
            file.extend_from_slice(&synch(depth * 27));
            for level in 0..depth {
                file.extend_from_slice(b"CHAP");
                file.extend_from_slice(&synch((depth - 1 - level) * 27 + 17));
                file.extend_from_slice(&[0u8; 19]);
            }
            for _ in 0..3 {
                let end = file.len() + 417;
                file.extend_from_slice(b"\xff\xfb\x90\x00");
                file.resize(end, 0u8);
            }
            assert_eq!(read(file.as_slice(), FileType::Mpeg).is_ok(), is_read);
        }
    }
}
