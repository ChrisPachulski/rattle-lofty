//! Putting pictures in files, with the bytes that lofty would write.
//!
//! Only these: ID3v2.4 at the start of MP3 and AAC files, FLAC picture blocks,
//! and the `covr` atom of MP4 files. The whole file is read, changed and written back.

use std::io::{Cursor, Read, Seek, SeekFrom};
use std::path::Path;

use crate::config::{MAX_JUNK_BYTES, PREFERRED_PADDING, WriteOptions};
use crate::error::{Result, invalid};
use crate::file::FileType;
use crate::picture::{MimeType, Picture};
use crate::probe::Probe;
use crate::read::id3;
use crate::read::stream::{Input, Memory};
use crate::tag::{Tag, TagType};
use crate::util::{position, synch};
use crate::write_atom::{Atom, meta_is_full};
use crate::write_block::{self, Block};
use crate::write_picture::as_flac_bytes;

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
        save(self, file)
    }
}

pub(crate) fn save(tag: &Tag, file: &mut Vec<u8>) -> Result<()> {
    let file_type = Probe::new(Cursor::new(file.as_slice())).guess_file_type()?.file_type();
    let pictures = tag.pictures();
    match (file_type, tag.tag_type()) {
        (Some(FileType::Mpeg | FileType::Aac), TagType::Id3v2) => write_id3v2(file, pictures),
        (Some(FileType::Flac), TagType::VorbisComments) => write_flac(file, pictures),
        (Some(FileType::Mp4), TagType::Mp4Ilst) => write_mp4(file, pictures),
        (Some(_), _) => invalid("writing this tag to this format is not supported"),
        (None, _) => invalid("unknown file type"),
    }
}

/// Replaces the bytes from `start` to `end`.
fn splice(file: &mut Vec<u8>, start: usize, end: usize, new: &[u8]) -> Result<()> {
    if start > end || end > file.len() {
        return invalid("range extends beyond file length");
    }
    let tail = file[end..].to_vec();
    file.truncate(start);
    file.extend_from_slice(new);
    file.extend_from_slice(tail.as_slice());
    Ok(())
}

fn write_id3v2(file: &mut Vec<u8>, pictures: &[Picture]) -> Result<()> {
    let mut frames = Vec::new();
    for picture in pictures {
        let mut content = vec![3u8];
        if let Some(mime) = picture.mime_type() {
            content.extend_from_slice(mime.as_str().as_bytes());
        }
        content.push(0);
        content.push(picture.pic_type().as_u8());
        content.extend_from_slice(picture.description().unwrap_or("").as_bytes());
        content.push(0);
        content.extend_from_slice(picture.data());

        frames.extend_from_slice(b"APIC");
        frames.extend_from_slice(&synch(content.len() as u32)?.to_be_bytes());
        frames.extend_from_slice(&[0u8, 0]);
        frames.extend_from_slice(content.as_slice());
    }
    let mut tag = Vec::new();
    if !frames.is_empty() {
        let size = synch(frames.len() as u32 + PREFERRED_PADDING)?;
        tag.extend_from_slice(b"ID3\x04\0\0");
        tag.extend_from_slice(&size.to_be_bytes());
        tag.extend_from_slice(frames.as_slice());
        tag.resize(tag.len() + PREFERRED_PADDING as usize, 0u8);
    }

    let mut input = Input::new(Memory { data: file.as_slice() }, file.len() as u64);
    let mut end = 0;
    if let Some(header) = id3::find_header_in_junk(&mut input, MAX_JUNK_BYTES)? {
        end = input.position() + u64::from(header.size);
        if header.footer {
            end += 10;
        }
    }
    splice(file, 0, end as usize, tag.as_slice())
}

const MAX_BLOCK: usize = 0xff_ffff;

fn write_flac(file: &mut Vec<u8>, pictures: &[Picture]) -> Result<()> {
    let mut input = Input::new(Memory { data: file.as_slice() }, file.len() as u64);
    id3::skip(&mut input)?;
    let mut reader = Cursor::new(file.as_slice());
    reader.seek(SeekFrom::Start(input.position()))?;
    let mut marker = [0u8; 4];
    reader.read_exact(&mut marker)?;
    if &marker != b"fLaC" {
        return invalid("file missing \"fLaC\" stream marker");
    }
    let start = position(&mut reader)?;
    let mut kept: Vec<(u8, Vec<u8>)> = Vec::new();
    let mut has_blocks_to_remove = false;
    let mut last = false;
    while !last {
        let block = Block::read_all(&mut reader)?;
        last = block.last;
        if kept.is_empty() && block.kind != write_block::STREAMINFO {
            return invalid("file missing mandatory STREAMINFO block");
        }
        if block.kind == write_block::PICTURE || block.kind == write_block::VORBIS_COMMENT {
            has_blocks_to_remove = true;
        } else {
            kept.push((block.kind, block.content));
        }
    }
    let end = position(&mut reader)?;
    if !has_blocks_to_remove && pictures.is_empty() {
        return Ok(());
    }

    let has_padding = kept.iter().any(|block| block.0 == write_block::PADDING);
    for picture in pictures {
        kept.push((write_block::PICTURE, as_flac_bytes(picture)));
    }
    if !has_padding {
        let used: u64 = kept.iter().map(|block| block.1.len() as u64 + 4).sum();
        let free = (end - start).saturating_sub(used).saturating_sub(4) as usize;
        let size = free.max(PREFERRED_PADDING as usize).min(MAX_BLOCK);
        kept.push((write_block::PADDING, vec![0u8; size]));
    }

    let mut metadata = Vec::new();
    let count = kept.len();
    for (at, (kind, content)) in kept.iter().enumerate() {
        if content.len() > MAX_BLOCK {
            return invalid("picture is too large");
        }
        let last = if at + 1 == count { 0x80 } else { 0 };
        let size = (content.len() as u32).to_be_bytes();
        metadata.extend_from_slice(&[*kind | last, size[1], size[2], size[3]]);
        metadata.extend_from_slice(content.as_slice());
    }
    splice(file, start as usize, end as usize, metadata.as_slice())
}

/// An `ilst` atom with one cover, or nothing if there are no pictures.
fn build_ilst(pictures: &[Picture]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    if pictures.is_empty() {
        return Ok(out);
    }
    let mut cover = Vec::new();
    for picture in pictures {
        let data_type = match picture.mime_type() {
            None => 0u8,
            Some(MimeType::Gif) => 12,
            Some(MimeType::Jpeg) => 13,
            Some(MimeType::Png) => 14,
            Some(MimeType::Bmp) => 27,
            Some(_) => {
                return invalid("attempted to write a picture with an unsupported MIME type");
            }
        };
        cover.extend_from_slice(&atom_size(picture.data().len() + 16)?);
        cover.extend_from_slice(b"data");
        cover.extend_from_slice(&[0u8, 0, 0, data_type, 0, 0, 0, 0]);
        cover.extend_from_slice(picture.data());
    }
    out.extend_from_slice(&atom_size(cover.len() + 16)?);
    out.extend_from_slice(b"ilst");
    out.extend_from_slice(&atom_size(cover.len() + 8)?);
    out.extend_from_slice(b"covr");
    out.extend_from_slice(cover.as_slice());
    Ok(out)
}

fn atom_size(size: usize) -> Result<[u8; 4]> {
    if size > u32::MAX as usize {
        return invalid("atom is too large");
    }
    Ok((size as u32).to_be_bytes())
}

/// A `free` atom, which has to be larger than its header.
fn free_atom(size: usize) -> Result<Vec<u8>> {
    if size <= 8 {
        return invalid("no room for padding");
    }
    let mut out = atom_size(size)?.to_vec();
    out.extend_from_slice(b"free");
    out.resize(size, 1u8);
    Ok(out)
}

/// A `meta` atom around an `ilst`.
fn build_meta(ilst: &[u8]) -> Result<Vec<u8>> {
    let mut out = atom_size(12 + 33 + ilst.len())?.to_vec();
    out.extend_from_slice(b"meta\0\0\0\0");
    out.extend_from_slice(b"\0\0\0\x21hdlr\0\0\0\0\0\0\0\0mdirappl\0\0\0\0\0\0\0\0\0");
    out.extend_from_slice(ilst);
    Ok(out)
}

/// The chunk offset tables in a container.
fn find_offset_tables<R: Read + Seek>(
    reader: &mut R,
    mut left: u64,
    in_moov: bool,
    tables: &mut Vec<Atom>,
    moov: &mut Option<Atom>,
) -> Result<()> {
    while left > 0 {
        let Some(atom) = Atom::read(reader, left)? else {
            if in_moov {
                return invalid("unable to read entire container");
            }
            break;
        };
        let is_moov = &atom.name == b"moov";
        let containers: [&[u8; 4]; 7] =
            [b"moov", b"udta", b"moof", b"trak", b"mdia", b"minf", b"stbl"];
        if containers.iter().any(|name| atom.name == **name) {
            // Only the first `moov` counts, but all are read.
            let counts = in_moov || (is_moov && moov.is_none());
            if is_moov && moov.is_none() {
                *moov = Some(atom);
            }
            let mut ignored = Vec::new();
            let tables = if counts { &mut *tables } else { &mut ignored };
            find_offset_tables(reader, atom.data_len(), true, tables, moov)?;
        } else {
            if in_moov && (&atom.name == b"stco" || &atom.name == b"co64") {
                tables.push(atom);
            }
            atom.skip(reader)?;
        }
        left = left.saturating_sub(atom.len);
    }
    Ok(())
}

fn find_child<R: Read + Seek>(
    reader: &mut R,
    mut left: u64,
    name: &[u8; 4],
) -> Result<Option<Atom>> {
    while left >= 8 {
        let Some(atom) = Atom::read(reader, left)? else {
            break;
        };
        if atom.name == *name {
            return Ok(Some(atom));
        }
        atom.skip(reader)?;
        left = left.saturating_sub(atom.len);
    }
    Ok(None)
}

fn set_atom_size(file: &mut [u8], atom: Atom, size: u64) -> Result<()> {
    let start = atom.start as usize;
    if atom.extended {
        file[start..start + 4].copy_from_slice(&1u32.to_be_bytes());
        file[start + 8..start + 16].copy_from_slice(&size.to_be_bytes());
    } else {
        file[start..start + 4].copy_from_slice(&atom_size(size as usize)?);
    }
    Ok(())
}

fn write_mp4(file: &mut Vec<u8>, pictures: &[Picture]) -> Result<()> {
    let old_len = file.len();
    let mut reader = Cursor::new(file.as_slice());
    let mut tables = Vec::new();
    let mut moov = None;
    find_offset_tables(&mut reader, old_len as u64, false, &mut tables, &mut moov)?;
    let Some(moov) = moov else {
        return invalid("file has no moov atom");
    };
    let ilst = build_ilst(pictures)?;

    reader.seek(SeekFrom::Start(moov.data_start()))?;
    let udta = find_child(&mut reader, moov.data_len(), b"udta")?;
    let Some(udta) = udta else {
        if ilst.is_empty() {
            return Ok(());
        }
        let meta = build_meta(ilst.as_slice())?;
        let mut new = atom_size(meta.len() + 8)?.to_vec();
        new.extend_from_slice(b"udta");
        new.extend_from_slice(meta.as_slice());
        let at = moov.data_start() as usize;
        splice(file, at, at, new.as_slice())?;
        set_atom_size(file, moov, moov.len + new.len() as u64)?;
        return move_offsets(file, old_len, at, &tables);
    };

    let Some(meta) = find_child(&mut reader, udta.data_len(), b"meta")? else {
        if ilst.is_empty() {
            return Ok(());
        }
        let new = build_meta(ilst.as_slice())?;
        let at = udta.data_start() as usize;
        splice(file, at, at, new.as_slice())?;
        set_atom_size(file, udta, udta.len + new.len() as u64)?;
        set_atom_size(file, moov, moov.len + new.len() as u64)?;
        return move_offsets(file, old_len, at, &tables);
    };

    // The atoms of `meta`, among which there may be an `ilst` and padding around it.
    meta_is_full(&mut reader)?;
    let mut atoms = Vec::new();
    let mut left = meta.data_len();
    while left >= 8 {
        let Some(atom) = Atom::read(&mut reader, left)? else {
            break;
        };
        atom.skip(&mut reader)?;
        left = left.saturating_sub(atom.len);
        // lofty leaves freeform atoms out of this list.
        if &atom.name != b"----" {
            atoms.push(atom);
        }
    }
    let (start, end) = match atoms.iter().position(|atom| &atom.name == b"ilst") {
        Some(at) => {
            let mut start = atoms[at].start;
            let mut end = start + atoms[at].len;
            if !ilst.is_empty() {
                for atom in atoms[..at].iter().rev() {
                    if &atom.name != b"free" {
                        break;
                    }
                    start = atom.start;
                }
                for atom in &atoms[at + 1..] {
                    if &atom.name != b"free" {
                        break;
                    }
                    end += atom.len;
                }
            }
            (start as usize, end as usize)
        }
        None if ilst.is_empty() => return Ok(()),
        None => ((meta.start + meta.len) as usize, (meta.start + meta.len) as usize),
    };

    let space = end - start;
    let mut new = ilst;
    if space > new.len() + 8 {
        // The rest becomes padding, and nothing moves.
        let padding = free_atom(space - new.len())?;
        new.extend_from_slice(padding.as_slice());
        return splice(file, start, end, new.as_slice());
    }
    if !new.is_empty() && new.len() < space {
        // Too little is left over for padding, so more is added.
        let missing = space - new.len();
        let size = if missing >= 8 { missing } else { PREFERRED_PADDING as usize };
        new.extend_from_slice(free_atom(size)?.as_slice());
    }
    splice(file, start, end, new.as_slice())?;
    let resized = |len: u64| len - space as u64 + new.len() as u64;
    if new.len() != space {
        set_atom_size(file, meta, resized(meta.len))?;
        set_atom_size(file, udta, resized(udta.len))?;
        set_atom_size(file, moov, resized(moov.len))?;
    }
    move_offsets(file, old_len, start, &tables)
}

/// Corrects the chunk offsets that point past `at`, where the file grew or shrank.
fn move_offsets(file: &mut [u8], old_len: usize, at: usize, tables: &[Atom]) -> Result<()> {
    let difference = file.len() as i64 - old_len as i64;
    if difference == 0 {
        return Ok(());
    }
    for table in tables {
        let mut pos = (table.data_start() + 4) as usize;
        if table.start as usize >= at {
            pos = (pos as i64 + difference) as usize;
        }
        let width = if &table.name == b"stco" { 4 } else { 8 };
        let Some(count) = file.get(pos..pos + 4) else {
            return invalid("offset table is too small");
        };
        let count = u32::from_be_bytes([count[0], count[1], count[2], count[3]]);
        pos += 4;
        for _ in 0..count {
            let Some(bytes) = file.get_mut(pos..pos + width) else {
                return invalid("offset table is too small");
            };
            let mut offset = 0u64;
            for byte in bytes.iter() {
                offset = offset << 8 | u64::from(*byte);
            }
            if offset >= at as u64 {
                let moved = offset.wrapping_add_signed(difference).to_be_bytes();
                bytes.copy_from_slice(&moved[8 - width..]);
            }
            pos += width;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ParseOptions;
    use crate::file::TaggedFileExt;
    use crate::picture::PictureType;

    fn round_trip(mut file: Vec<u8>, tag_type: TagType) -> Vec<u8> {
        let original = file.clone();
        for data in [b"\xff\xd8\xff\xe0 some image".to_vec(), b"another image".to_vec()] {
            let picture = Picture::unchecked(data.clone())
                .pic_type(PictureType::CoverFront)
                .mime_type(MimeType::Jpeg)
                .build();
            let mut tag = Tag::new(tag_type);
            tag.push_picture(picture);
            save(&tag, &mut file).unwrap();

            let probe = Probe::new(Cursor::new(file.as_slice()));
            let options = ParseOptions::new().read_properties(false);
            let read = probe.options(options).guess_file_type().unwrap().read().unwrap();
            assert_eq!(read.primary_tag_type(), tag_type);
            assert_eq!(read.tags().len(), 1);
            let pictures = read.tags()[0].pictures();
            assert_eq!(pictures.len(), 1);
            assert_eq!(pictures[0].data(), data.as_slice());
            assert_eq!(pictures[0].mime_type(), Some(&MimeType::Jpeg));
        }
        assert!(file.len() > original.len());
        file
    }

    #[test]
    fn mp3() {
        let mut frames = Vec::new();
        for _ in 0..2 {
            let end = frames.len() + 417;
            frames.extend_from_slice(b"\xff\xfb\x90\x00");
            frames.resize(end, 0u8);
        }
        let written = round_trip(frames.clone(), TagType::Id3v2);
        assert!(written.starts_with(b"ID3\x04"));
        assert!(written.ends_with(frames.as_slice()));
    }

    #[test]
    fn flac() {
        let mut file = b"fLaC\x80\0\0\x22".to_vec();
        file.extend_from_slice(&[1u8; 34]);
        file.extend_from_slice(b"\xff\xf8audio");
        let written = round_trip(file, TagType::VorbisComments);
        assert!(written.ends_with(b"\xff\xf8audio"));
    }

    #[test]
    fn mp4_and_its_chunk_offsets() {
        // One chunk, at the first byte of the media data.
        let mut file = b"\0\0\0\x10ftypM4A \0\0\0\0\0\0\0\x1cmoov".to_vec();
        file.extend_from_slice(b"\0\0\0\x14stco\0\0\0\0\0\0\0\x01\0\0\0\x34");
        file.extend_from_slice(b"\0\0\0\x0dmdataudio");
        assert_eq!(&file[0x34..], b"audio");
        let written = round_trip(file, TagType::Mp4Ilst);
        let at = written.windows(4).position(|w| w == b"stco").unwrap() + 12;
        let offset = u32::from_be_bytes([
            written[at],
            written[at + 1],
            written[at + 2],
            written[at + 3],
        ]);
        assert_eq!(&written[offset as usize..], b"audio");
    }
}
