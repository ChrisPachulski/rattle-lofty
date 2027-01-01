//! Cover pictures read from small audio files.

use std::io::Cursor;
use std::time::{Duration, Instant};

use rattle_lofty::config::{ParseOptions, WriteOptions};
use rattle_lofty::file::TaggedFileExt;
use rattle_lofty::picture::{MimeType, Picture, PictureType};
use rattle_lofty::prelude::TagExt;
use rattle_lofty::probe::Probe;
use rattle_lofty::tag::{Tag, TagType};

use crate::tools::{Checksum, Random, report};

const FILES: usize = 10_000;

fn noise(random: &mut Random, len: usize) -> Vec<u8> {
    let mut out = Vec::new();
    for _ in 0..len {
        out.push(random.below(256) as u8);
    }
    out
}

fn text_frame(id: &str, text: &str) -> Vec<u8> {
    let mut out = id.as_bytes().to_vec();
    out.extend_from_slice(&[0u8, 0, 0, text.len() as u8 + 1, 0, 0, 3]);
    out.extend_from_slice(text.as_bytes());
    out
}

/// An MP3 with a title, an artist and a year, then two frames of audio.
fn mp3(random: &mut Random) -> Vec<u8> {
    let mut frames = text_frame("TIT2", "A title of some length");
    frames.extend_from_slice(text_frame("TPE1", "An artist").as_slice());
    frames.extend_from_slice(text_frame("TDRC", "2021-03-04").as_slice());
    let mut out = b"ID3\x04\0\0\0\0\0".to_vec();
    out.push(frames.len() as u8);
    out.extend_from_slice(frames.as_slice());
    for _ in 0..2 {
        let end = out.len() + 417;
        out.extend_from_slice(b"\xff\xfb\x90\x00");
        out.resize(end, random.below(128) as u8);
    }
    out
}

fn flac(random: &mut Random) -> Vec<u8> {
    let mut out = b"fLaC\x80\0\0\x22".to_vec();
    out.extend_from_slice(noise(random, 34).as_slice());
    out.extend_from_slice(b"\xff\xf8");
    out.extend_from_slice(noise(random, 400).as_slice());
    out
}

fn m4a(random: &mut Random) -> Vec<u8> {
    let mut out = b"\0\0\0\x10ftypM4A \0\0\0\0\0\0\0\x1cmoov".to_vec();
    out.extend_from_slice(b"\0\0\0\x14stco\0\0\0\0\0\0\0\x01\0\0\0\x34");
    out.extend_from_slice(b"\0\0\x01\x98mdat");
    out.extend_from_slice(noise(random, 400).as_slice());
    out
}

pub fn run() {
    let mut random = Random::new(3);
    let mut spent = Duration::ZERO;
    let mut read = Checksum::new();
    for i in 0..FILES {
        let (mut file, tag_type) = match i % 3 {
            0 => (mp3(&mut random), TagType::Id3v2),
            1 => (flac(&mut random), TagType::VorbisComments),
            _ => (m4a(&mut random), TagType::Mp4Ilst),
        };
        // Most files have a cover; some have none.
        if random.below(5) > 0 {
            let len = 200 + random.below(4000) as usize;
            let picture = Picture::unchecked(noise(&mut random, len))
                .pic_type(PictureType::CoverFront)
                .mime_type(MimeType::Jpeg)
                .build();
            let mut tag = Tag::new(tag_type);
            tag.push_picture(picture);
            tag.save_to(&mut file, WriteOptions::default()).expect("writes");
        }
        read.add_bytes(file.as_slice());

        let start = Instant::now();
        let tagged = Probe::new(Cursor::new(file.as_slice()))
            .options(ParseOptions::new().read_properties(false))
            .guess_file_type()
            .expect("can be read")
            .read()
            .expect("has tags");
        spent += start.elapsed();
        for tag in tagged.tags() {
            for picture in tag.pictures() {
                read.add(u64::from(picture.pic_type().as_u8()));
                read.add_bytes(picture.data());
            }
        }
    }
    report("audio_tags_read", FILES, spent, read);
}
