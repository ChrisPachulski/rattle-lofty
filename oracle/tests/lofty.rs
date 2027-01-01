//! rattle_lofty against lofty 0.25.5, over files built here in every format it reads.

use std::collections::BTreeMap;
use std::io::{Cursor, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};

use oracle_lofty::{Random, mutate};

/// What a file holds, as text, or `None` if it is refused. The two crates have the same names, so one
/// macro writes both readers. `Err` is a panic.
macro_rules! reader {
    ($name:ident, $write:ident, $lofty:ident) => {
        fn $name(bytes: &[u8], extension: &str) -> Result<Option<String>, ()> {
            use $lofty::config::ParseOptions;
            use $lofty::file::{FileType, TaggedFileExt};
            use $lofty::probe::Probe;
            catch_unwind(AssertUnwindSafe(|| {
                let reader = Cursor::new(bytes);
                let path = std::path::PathBuf::from(format!("a.{extension}"));
                let probe = match FileType::from_path(&path) {
                    Some(file_type) => Probe::with_file_type(reader, file_type),
                    None => Probe::new(reader),
                };
                let options = ParseOptions::new().read_properties(false);
                let file = probe.options(options).guess_file_type().ok()?.read().ok()?;
                let mut out = format!("{:?} {:?}", file.file_type(), file.primary_tag_type());
                for tag in file.tags() {
                    out += &format!("\n{:?}", tag.tag_type());
                    for p in tag.pictures() {
                        let (kind, mime, about) = (p.pic_type(), p.mime_type(), p.description());
                        out += &format!("\n  {kind:?} {mime:?} {about:?} {:02x?}", p.data());
                    }
                }
                Some(out)
            }))
            .map_err(|_| ())
        }

        /// The file with these pictures in it: their types, kinds of image and data.
        fn $write(bytes: &[u8], tag: usize, pictures: &[(u8, usize, Vec<u8>)]) -> Option<Vec<u8>> {
            use $lofty::config::WriteOptions;
            use $lofty::picture::{MimeType, Picture, PictureType};
            use $lofty::prelude::*;
            use $lofty::tag::{Tag, TagType};
            catch_unwind(AssertUnwindSafe(|| {
                let types = [TagType::Id3v2, TagType::VorbisComments, TagType::Mp4Ilst];
                let mut tag = Tag::new(types[tag]);
                for (kind, mime, data) in pictures {
                    let mut picture =
                        Picture::unchecked(data.clone()).pic_type(PictureType::from_u8(*kind));
                    match mime {
                        0 => {}
                        1 => picture = picture.mime_type(MimeType::Png),
                        2 => picture = picture.mime_type(MimeType::Jpeg),
                        3 => picture = picture.mime_type(MimeType::Gif),
                        _ => picture = picture.mime_type(MimeType::Bmp),
                    }
                    tag.push_picture(picture.build());
                }
                save!($lofty, tag, bytes)
            }))
            .ok()?
        }
    };
}

macro_rules! save {
    (rattle_lofty, $tag:ident, $bytes:ident) => {{
        let mut file = $bytes.to_vec();
        $tag.save_to(&mut file, WriteOptions::default()).ok()?;
        Some(file)
    }};
    (lofty, $tag:ident, $bytes:ident) => {{
        let mut file = Cursor::new($bytes.to_vec());
        $tag.save_to(&mut file, WriteOptions::default()).ok()?;
        Some(file.into_inner())
    }};
}

reader!(ours, ours_writes, rattle_lofty);
reader!(theirs, theirs_writes, lofty);

fn synch(n: usize) -> [u8; 4] {
    [(n >> 21) as u8 & 127, (n >> 14) as u8 & 127, (n >> 7) as u8 & 127, n as u8 & 127]
}

fn unsynchronise(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for byte in data {
        out.push(*byte);
        if *byte == 0xff {
            out.push(0);
        }
    }
    out
}

fn zlib(random: &mut Random, data: &[u8]) -> Vec<u8> {
    let level = flate2::Compression::new(random.below(10) as u32);
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), level);
    encoder.write_all(data).unwrap();
    encoder.finish().unwrap()
}

/// The start of a real image, or not, and then noise that has frame syncs in it.
fn image(random: &mut Random) -> Vec<u8> {
    let heads: [&[u8]; 9] = [
        b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\x01\0\0\0\x02\0\x08\x02\0\0\0abcd",
        b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\x01\0\0\0\x02\0\x08\x03\0\0\0abcd\0\0\0\x01gAMA_abcd\0\0\0\x09PLTE",
        b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\x01\0\0\0\x02\0\x10\x06\0\0\0abcd",
        b"\xff\xd8\xff\xe0\0\x04ab\xff\xdb\0\x05abc\xff\xc0\0\x11\x08\0\x10\0\x20\x03",
        b"\xff\xd8\xff\xe0\0\x04ab\xff\xda\0\x05abc",
        b"GIF89a",
        b"BM",
        b"II*\0",
        b"",
    ];
    let mut out = heads[random.below(9) as usize].to_vec();
    for _ in 0..random.below(60) {
        out.push(match random.below(6) {
            0 => 0xff,
            1 => 0,
            _ => random.next() as u8,
        });
    }
    out
}

fn words(random: &mut Random) -> String {
    const WORDS: [&str; 9] = ["cover", "", "é", "漢字", "a b", "2021", "𠮷", "3/7", "x"];
    let mut out = String::new();
    for _ in 0..random.below(3) {
        out += WORDS[random.below(9) as usize];
    }
    out
}

/// Text in one of ID3v2's encodings, without a terminator.
fn encoded(random: &mut Random, encoding: u8, text: &str) -> Vec<u8> {
    match encoding {
        0 => text.chars().map(|c| if (c as u32) < 256 { c as u8 } else { b'?' }).collect(),
        1 | 2 => {
            let big = encoding == 2 || random.chance(3);
            let mut out = Vec::new();
            // Now and then without its mark.
            if encoding == 1 && !random.chance(12) {
                out.extend_from_slice(if big { b"\xfe\xff" } else { b"\xff\xfe" });
            }
            for unit in text.encode_utf16() {
                out.extend_from_slice(&if big { unit.to_be_bytes() } else { unit.to_le_bytes() });
            }
            out
        }
        _ => text.as_bytes().to_vec(),
    }
}

fn terminated(random: &mut Random, encoding: u8) -> Vec<u8> {
    let text = words(random);
    let mut out = encoded(random, encoding, &text);
    out.push(0);
    if encoding == 1 || encoding == 2 {
        out.push(0);
    }
    out
}

fn frame_content(random: &mut Random, id: &str, version: u8) -> Vec<u8> {
    let encoding = if random.chance(40) {
        4
    } else if version == 2 && !random.chance(20) {
        random.below(2) as u8
    } else {
        random.below(4) as u8
    };
    let mut out = Vec::new();
    match id {
        "APIC" | "PIC" => {
            out.push(encoding);
            if id == "PIC" {
                let format: &[u8] = [b"PNG", b"JPG", b"PNG", b"GIF"][random.below(4) as usize];
                out.extend_from_slice(format);
            } else {
                let mimes = ["image/png", "image/jpeg", "IMAGE/JPG", "", "image/gif", "-->", "image/webp"];
                out.extend_from_slice(mimes[random.below(7) as usize].as_bytes());
                out.push(0);
            }
            out.push(random.below(24) as u8);
            out.extend(terminated(random, encoding));
            out.extend(image(random));
        }
        "TXXX" | "TXX" | "WXXX" | "WXX" => {
            out.push(encoding);
            out.extend(terminated(random, encoding));
            let text = words(random);
            out.extend(encoded(random, encoding, &text));
        }
        "COMM" | "USLT" | "COM" | "ULT" => {
            out.push(encoding);
            out.extend_from_slice(b"eng");
            out.extend(terminated(random, encoding));
            let text = words(random);
            out.extend(encoded(random, encoding, &text));
        }
        "TIPL" | "TMCL" | "IPLS" | "IPL" => {
            out.push(encoding);
            for _ in 0..random.below(5) {
                out.extend(terminated(random, encoding));
            }
        }
        "UFID" | "PRIV" | "UFI" => {
            out.extend(terminated(random, 0));
            out.extend(random_bytes(random, 12));
        }
        "RVA2" => {
            out.extend(terminated(random, 0));
            for _ in 0..random.below(3) {
                out.extend_from_slice(&[1, 0, 5, 12, 1, 2]);
            }
        }
        "OWNE" => {
            out.push(encoding);
            out.extend_from_slice(b"USD1\020210304");
            let text = words(random);
            out.extend(encoded(random, encoding, &text));
        }
        "ETCO" => {
            out.push(random.range(1, 2) as u8);
            for _ in 0..random.below(3) {
                out.extend_from_slice(&[2, 0, 0, 1, 1]);
            }
        }
        "TDRC" | "TDOR" | "TYER" | "TORY" | "TDEN" => {
            out.push(encoding);
            let dates = ["2021", "2021-03-04", "2021-03-04T05:06:07", "20210304", "", "202", "x", "2021-3"];
            let date = dates[random.below(8) as usize];
            out.extend(encoded(random, encoding, date));
        }
        "POPM" | "POP" => {
            out.extend(terminated(random, 0));
            out.push(196);
            out.extend(random_bytes(random, 5));
        }
        "CHAP" => {
            out.extend(terminated(random, 0));
            out.extend(random.bytes(16));
            if version > 2 && random.chance(2) {
                out.extend(frame(random, version));
            }
        }
        "CTOC" => {
            out.extend(terminated(random, 0));
            let count = random.below(3) as u8;
            out.extend_from_slice(&[3, count]);
            for _ in 0..count {
                out.extend(terminated(random, 0));
            }
        }
        "WOAR" | "WAR" => out.extend(terminated(random, 0)),
        "MCDI" | "GEOB" | "XYZW" | "MCI" => out.extend(random_bytes(random, 20)),
        // The rest are text.
        _ => {
            out.push(encoding);
            let text = words(random);
            out.extend(encoded(random, encoding, &text));
        }
    }
    out
}

fn random_bytes(random: &mut Random, most: u64) -> Vec<u8> {
    let len = random.below(most) as usize;
    random.bytes(len)
}

fn frame(random: &mut Random, version: u8) -> Vec<u8> {
    const LONG: [&str; 29] = [
        "TIT2", "TALB", "TPE1", "TRCK", "TCON", "MVNM", "TXXX", "WXXX", "COMM", "USLT", "TIPL",
        "TMCL", "IPLS", "UFID", "PRIV", "RVA2", "OWNE", "ETCO", "TDRC", "TDOR", "TYER", "TORY",
        "TDEN", "POPM", "CHAP", "CTOC", "WOAR", "MCDI", "XYZW",
    ];
    const SHORT: [&str; 14] = [
        "TT2", "TAL", "TP1", "TRK", "TXX", "WXX", "COM", "ULT", "IPL", "UFI", "POP", "WAR", "MCI",
        "TYE",
    ];
    if version == 2 || (version == 3 && random.chance(12)) {
        let id = if random.chance(3) { "PIC" } else { SHORT[random.below(14) as usize] };
        let content = frame_content(random, id, version);
        let mut out = id.as_bytes().to_vec();
        if version == 2 {
            out.extend_from_slice(&(content.len() as u32).to_be_bytes()[1..]);
        } else {
            out.push(0);
            out.extend_from_slice(&(content.len() as u32).to_be_bytes());
            out.extend_from_slice(&[0, 0]);
        }
        out.extend(content);
        return out;
    }
    let id = if random.chance(3) { "APIC" } else { LONG[random.below(29) as usize] };
    let mut content = frame_content(random, id, version);
    let mut flags = 0u16;
    let mut extra = Vec::new();
    let mut original = content.len();
    if random.chance(6) {
        let compressed = random.chance(2);
        let encrypted = random.chance(6);
        let grouped = random.chance(3);
        let unsynchronised = version == 4 && random.chance(2);
        let length = version == 4 && random.chance(2);
        if compressed {
            if random.chance(8) {
                // More than the decompressor hands out at once.
                let len = random.range(20_000, 90_000);
                let start = random.next();
                content.extend((0..len).map(|i| (start ^ i * i / 700) as u8 & 0x3f));
                original = content.len();
            }
            content = zlib(random, &content);
        }
        if unsynchronised {
            content = unsynchronise(&content);
        }
        if encrypted {
            extra.push(1);
        }
        if grouped {
            extra.push(2);
        }
        if length || compressed {
            extra.extend_from_slice(&synch(original));
        }
        let bits: [(bool, u16, u16); 5] = [
            (compressed, 0x08, 0x80),
            (encrypted, 0x04, 0x40),
            (grouped, 0x40, 0x20),
            (unsynchronised, 0x02, 0),
            (length, 0x01, 0),
        ];
        for (set, four, three) in bits {
            if set {
                flags |= if version == 4 { four } else { three };
            }
        }
        if random.chance(4) {
            flags |= 0x4000;
        }
    }
    extra.extend(content);
    let mut out = id.as_bytes().to_vec();
    if version == 4 {
        out.extend_from_slice(&synch(extra.len()));
    } else {
        out.extend_from_slice(&(extra.len() as u32).to_be_bytes());
    }
    out.extend_from_slice(&flags.to_be_bytes());
    out.extend(extra);
    out
}

fn id3v2(random: &mut Random) -> Vec<u8> {
    let version = random.range(2, 4) as u8;
    let mut body = Vec::new();
    let mut flags = 0u8;
    if version > 2 && random.chance(8) {
        flags |= 0x40;
        // Its size, one byte of flags, the flags.
        body.extend_from_slice(if version == 4 { &[0, 0, 0, 6, 1, 0] } else { &[0, 0, 0, 6, 0, 0] });
    }
    let mut last = Vec::new();
    for _ in 0..random.below(6) {
        // A frame may come twice.
        if last.is_empty() || !random.chance(6) {
            last = frame(random, version);
        }
        body.extend_from_slice(&last);
    }
    if version < 4 && random.chance(5) {
        flags |= 0x80;
        body = unsynchronise(&body);
    }
    if random.chance(2) {
        body.resize(body.len() + random.below(40) as usize, 0);
    }
    let mut out = b"ID3".to_vec();
    let footer = version == 4 && random.chance(8);
    if footer {
        flags |= 0x10;
    }
    out.extend_from_slice(&[version, 0, flags]);
    out.extend_from_slice(&synch(body.len()));
    out.extend(body);
    if footer {
        let mut end = b"3DI".to_vec();
        end.extend_from_slice(&out[3..10].to_vec());
        out.extend(end);
    }
    out
}

fn ape_tag(random: &mut Random) -> Vec<u8> {
    let mut items = Vec::new();
    let count = random.below(4) as u32;
    for _ in 0..count {
        let keys = ["Title", "Cover Art (Front)", "Artist", "Track", "Disc", "ID3", "x"];
        let known = if random.chance(8) { 7 } else { 5 };
        let key = keys[random.below(known) as usize];
        let (kind, value) = if key.starts_with("Cover") {
            let mut value = b"cover.jpg\0".to_vec();
            value.extend(image(random));
            (1u32, value)
        } else {
            (0, words(random).into_bytes())
        };
        items.extend_from_slice(&(value.len() as u32).to_le_bytes());
        items.extend_from_slice(&(kind << 1).to_le_bytes());
        items.extend_from_slice(key.as_bytes());
        items.push(0);
        items.extend(value);
    }
    let edge = |flags: u32| {
        let mut out = b"APETAGEX".to_vec();
        out.extend_from_slice(&2000u32.to_le_bytes());
        out.extend_from_slice(&(items.len() as u32 + 32).to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&flags.to_le_bytes());
        out.extend_from_slice(&[0; 8]);
        out
    };
    let mut out = edge(0xa000_0000);
    out.extend_from_slice(&items);
    out.extend(edge(0x8000_0000));
    out
}

fn trailing_tags(random: &mut Random, out: &mut Vec<u8>) {
    if random.chance(3) {
        out.extend(ape_tag(random));
    }
    if random.chance(6) {
        let body = b"LYRICSBEGININD00002115";
        out.extend_from_slice(body);
        out.extend_from_slice(format!("{:06}", body.len()).as_bytes());
        out.extend_from_slice(b"LYRICS200");
    }
    if random.chance(3) {
        let mut tag = b"TAGA title".to_vec();
        tag.resize(128, if random.chance(2) { 0 } else { 0x20 });
        out.extend(tag);
    }
}

fn mpeg(random: &mut Random) -> Vec<u8> {
    let mut out = Vec::new();
    if random.chance(8) {
        out.resize(random.below(1100) as usize, if random.chance(2) { 0 } else { 0x41 });
    }
    for _ in 0..random.below(3) {
        out.extend(id3v2(random));
    }
    if random.chance(12) {
        out.extend(ape_tag(random));
    }
    let headers: [([u8; 4], usize); 4] = [
        ([0xff, 0xfb, 0x90, 0x00], 417),
        ([0xff, 0xfb, 0x92, 0x00], 418),
        ([0xff, 0xf3, 0x10, 0x00], 52),
        ([0xff, 0xff, 0x14, 0x00], 32),
    ];
    let (header, len) = headers[random.below(4) as usize];
    for _ in 0..random.below(4) {
        let start = out.len();
        out.extend_from_slice(&header);
        out.resize(start + len, random.below(3) as u8 * 0x55);
    }
    trailing_tags(random, &mut out);
    out
}

fn aac(random: &mut Random) -> Vec<u8> {
    let mut out = Vec::new();
    for _ in 0..random.below(3) {
        out.extend(id3v2(random));
    }
    let protected = random.chance(3);
    for _ in 0..random.below(4) {
        let len = 40usize;
        let mut frame = vec![0xff, if protected { 0xf0 } else { 0xf1 }, 0x50, 0x80];
        frame.extend_from_slice(&[(len >> 3) as u8, (len << 5) as u8 | 0x1f, 0xfc]);
        frame.resize(len, 0x21);
        out.extend(frame);
    }
    if random.chance(3) {
        out.extend_from_slice(b"TAG");
        out.resize(out.len() + 125, 0);
    }
    out
}

fn flac_picture(random: &mut Random) -> Vec<u8> {
    let data = image(random);
    let mimes = ["image/png", "image/jpeg", "", "image/x"];
    let mime = mimes[random.below(4) as usize];
    let about = words(random);
    let mut out = (random.below(23) as u32).to_be_bytes().to_vec();
    out.extend_from_slice(&(mime.len() as u32).to_be_bytes());
    out.extend_from_slice(mime.as_bytes());
    out.extend_from_slice(&(about.len() as u32).to_be_bytes());
    out.extend_from_slice(about.as_bytes());
    out.extend_from_slice(&[0; 16]);
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend(data);
    out
}

fn comments(random: &mut Random) -> Vec<u8> {
    let vendor = if random.chance(8) { b"\xff\xfevendor".to_vec() } else { b"vendor".to_vec() };
    let mut out = (vendor.len() as u32).to_le_bytes().to_vec();
    out.extend(vendor);
    let count = random.below(5) as u32;
    out.extend_from_slice(&count.to_le_bytes());
    for _ in 0..count {
        let comment = match random.below(6) {
            0 | 1 => {
                let picture = flac_picture(random);
                let key = ["METADATA_BLOCK_PICTURE=", "metadata_block_picture="];
                let text = data_encoding::BASE64.encode(&picture);
                format!("{}{text}", key[random.below(2) as usize]).into_bytes()
            }
            2 => format!("COVERART={}", data_encoding::BASE64.encode(&image(random))).into_bytes(),
            3 => b"no equals sign".to_vec(),
            4 => b"TITLE=\xff\xfe".to_vec(),
            _ => format!("TRACKNUMBER={}", words(random)).into_bytes(),
        };
        out.extend_from_slice(&(comment.len() as u32).to_le_bytes());
        out.extend(comment);
    }
    out
}

fn flac(random: &mut Random) -> Vec<u8> {
    let mut out = if random.chance(5) { id3v2(random) } else { Vec::new() };
    out.extend_from_slice(b"fLaC");
    let mut blocks = vec![(0u8, vec![0x11; 34])];
    for _ in 0..random.below(5) {
        blocks.push(match random.below(6) {
            0 | 1 => (4, comments(random)),
            2 | 3 => (6, flac_picture(random)),
            4 => (1, vec![0; random.below(1500) as usize]),
            _ => (3, vec![1; 18]),
        });
    }
    let count = blocks.len();
    for (at, (kind, content)) in blocks.into_iter().enumerate() {
        out.push(kind | if at + 1 == count { 0x80 } else { 0 });
        out.extend_from_slice(&(content.len() as u32).to_be_bytes()[1..]);
        out.extend(content);
    }
    out.extend_from_slice(b"\xff\xf8\x69\x08");
    out.extend(random_bytes(random, 100));
    out
}

fn ogg_pages(random: &mut Random, packets: &[Vec<u8>]) -> Vec<u8> {
    // The lacing values of all packets, spread over pages of any number of segments.
    let mut segments: Vec<Vec<u8>> = Vec::new();
    for packet in packets {
        let mut rest = packet.as_slice();
        while rest.len() >= 255 {
            segments.push(rest[..255].to_vec());
            rest = &rest[255..];
        }
        segments.push(rest.to_vec());
    }
    let mut out = Vec::new();
    let mut at = 0;
    let mut sequence = 0u32;
    while at < segments.len() {
        // The first packet has a page to itself, as the format asks.
        let count = if at == 0 { 1 } else { random.range(1, 255) as usize };
        let page = &segments[at..(at + count).min(segments.len())];
        out.extend_from_slice(b"OggS\0");
        out.push(if at == 0 { 2 } else { 0 });
        out.extend_from_slice(&[0; 8]);
        out.extend_from_slice(&[9, 9, 9, 9]);
        out.extend_from_slice(&sequence.to_le_bytes());
        out.extend_from_slice(&[0; 4]);
        out.push(page.len() as u8);
        out.extend(page.iter().map(|segment| segment.len() as u8));
        for segment in page {
            out.extend_from_slice(segment);
        }
        at += page.len();
        sequence += 1;
    }
    out
}

fn ogg(random: &mut Random) -> (&'static str, Vec<u8>) {
    let tail = random_bytes(random, 600);
    let (name, first, head): (&'static str, Vec<u8>, &[u8]) = match random.below(3) {
        0 => {
            let mut first = b"\x01vorbis\0\0\0\0\x02\x44\xac\0\0".to_vec();
            first.resize(29, 0);
            first.push(1);
            ("Vorbis", first, b"\x03vorbis")
        }
        1 => ("Opus", b"OpusHead\x01\x02\0\0\x80\xbb\0\0\0\0\0".to_vec(), b"OpusTags"),
        _ => {
            let mut first = b"Speex   1.2".to_vec();
            first.resize(80, 0);
            ("Speex", first, b"")
        }
    };
    let mut comment = head.to_vec();
    comment.extend(comments(random));
    if name == "Vorbis" {
        comment.push(1);
    }
    let mut setup = b"\x05vorbis".to_vec();
    setup.extend_from_slice(&tail);
    (name, ogg_pages(random, &[first, comment, setup, tail]))
}

fn chunk(random: &mut Random, big: bool, name: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let len = data.len() as u32;
    let mut out = name.to_vec();
    out.extend_from_slice(&if big { len.to_be_bytes() } else { len.to_le_bytes() });
    out.extend_from_slice(data);
    // Some writers forget the padding.
    if len % 2 == 1 && !random.chance(5) {
        out.push(0);
    }
    out
}

fn wav(random: &mut Random) -> Vec<u8> {
    let mut body = b"WAVE".to_vec();
    body.extend(chunk(random, false, b"fmt ", &[1, 0, 1, 0, 0x44, 0xac, 0, 0, 0, 0, 1, 0, 2, 0, 16, 0]));
    for _ in 0..random.below(5) {
        let next = match random.below(5) {
            0 => {
                let mut list = if random.chance(5) { b"adtl".to_vec() } else { b"INFO".to_vec() };
                for _ in 0..random.below(4) {
                    let mut text = words(random).into_bytes();
                    text.push(0);
                    list.extend(chunk(random, false, b"INAM", &text));
                }
                chunk(random, false, b"LIST", &list)
            }
            1 | 2 => {
                let tag = id3v2(random);
                let name = if random.chance(2) { b"ID3 " } else { b"id3 " };
                chunk(random, false, name, &tag)
            }
            _ => {
                let data = random_bytes(random, 50);
                chunk(random, false, b"data", &data)
            }
        };
        body.extend(next);
    }
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend(body);
    out
}

fn aiff(random: &mut Random) -> Vec<u8> {
    let mut body = if random.chance(2) { b"AIFF".to_vec() } else { b"AIFC".to_vec() };
    body.extend(chunk(random, true, b"COMM", &[0, 1, 0, 0, 0, 9, 0, 16, 0x40, 0xe, 0xac, 0x44, 0, 0, 0, 0, 0, 0]));
    for _ in 0..random.below(6) {
        let name: &[u8; 4] =
            [b"NAME", b"AUTH", b"(c) ", b"ANNO", b"COMT", b"ID3 ", b"id3 ", b"SSND"]
                [random.below(8) as usize];
        let data = match name {
            b"ID3 " | b"id3 " => id3v2(random),
            b"COMT" => {
                let count = random.below(4) as u16;
                let mut data = count.to_be_bytes().to_vec();
                for _ in 0..count {
                    let text = words(random);
                    data.extend_from_slice(&[0, 0, 0, 1, 0, 2]);
                    data.extend_from_slice(&(text.len() as u16).to_be_bytes());
                    data.extend_from_slice(text.as_bytes());
                    if text.len() % 2 == 1 {
                        data.push(0);
                    }
                }
                data
            }
            _ => words(random).into_bytes(),
        };
        body.extend(chunk(random, true, name, &data));
    }
    let mut out = b"FORM".to_vec();
    out.extend_from_slice(&(body.len() as u32).to_be_bytes());
    out.extend(body);
    out
}

fn atom(random: &mut Random, name: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    if random.chance(20) {
        out.extend_from_slice(&1u32.to_be_bytes());
        out.extend_from_slice(name);
        out.extend_from_slice(&(body.len() as u64 + 16).to_be_bytes());
    } else {
        out.extend_from_slice(&(body.len() as u32 + 8).to_be_bytes());
        out.extend_from_slice(name);
    }
    out.extend_from_slice(body);
    out
}

fn data_atom(random: &mut Random, kind: u8, data: &[u8]) -> Vec<u8> {
    let mut body = vec![u8::from(random.chance(30)), 0, 0, kind, 0, 0, 0, 0];
    body.extend_from_slice(data);
    atom(random, b"data", &body)
}

fn ilst(random: &mut Random) -> Vec<u8> {
    let mut body = Vec::new();
    for _ in 0..random.below(5) {
        let next = match random.below(6) {
            0 | 1 | 2 => {
                let mut covers = Vec::new();
                for _ in 0..random.below(3) {
                    let kinds = [13, 14, 0, 12, 27, 1];
                    let known = if random.chance(4) { 6 } else { 5 };
                    let kind = kinds[random.below(known) as usize];
                    let data = image(random);
                    covers.extend(data_atom(random, kind, &data));
                    if random.chance(8) {
                        covers.extend(atom(random, b"name", b"cover.jpg"));
                    }
                }
                atom(random, b"covr", &covers)
            }
            3 => {
                let mut free = atom(random, b"mean", b"\0\0\0\0com.apple.iTunes");
                free.extend(atom(random, b"name", b"\0\0\0\0LABEL"));
                let text = words(random);
                free.extend(data_atom(random, 1, text.as_bytes()));
                atom(random, b"----", &free)
            }
            4 => {
                let data = data_atom(random, 0, &[0, 0, 0, 3, 0, 7, 0, 0]);
                atom(random, b"trkn", &data)
            }
            _ => {
                let text = words(random);
                let data = data_atom(random, 1, text.as_bytes());
                atom(random, b"\xa9nam", &data)
            }
        };
        body.extend(next);
    }
    if random.chance(4) {
        body.extend(atom(random, b"free", &[0; 9]));
    }
    atom(random, b"ilst", &body)
}

fn mp4(random: &mut Random) -> Vec<u8> {
    let mut out = atom(random, b"ftyp", b"M4A \0\0\x02\0isomiso2");
    let media_first = random.chance(2);
    if media_first {
        out.extend(atom(random, b"mdat", &[7; 64]));
    }
    // One track with chunk offsets into the media data or anywhere.
    let mut offsets = b"\0\0\0\0\0\0\0\x02".to_vec();
    let table: &[u8; 4] = if random.chance(3) { b"co64" } else { b"stco" };
    for _ in 0..2 {
        let offset = random.below(3000);
        if table == b"co64" {
            offsets.extend_from_slice(&offset.to_be_bytes());
        } else {
            offsets.extend_from_slice(&(offset as u32).to_be_bytes());
        }
    }
    let mut track = atom(random, table, &offsets);
    for name in [b"stbl", b"minf", b"mdia", b"trak"] {
        track = atom(random, name, &track);
    }
    let mut udtas = Vec::new();
    for _ in 0..[1, 1, 1, 0, 2][random.below(5) as usize] {
        let mut meta = if random.chance(5) { Vec::new() } else { vec![0; 4] };
        meta.extend(atom(random, b"hdlr", b"\0\0\0\0\0\0\0\0mdirappl\0\0\0\0\0\0\0\0\0"));
        if random.chance(5) {
            meta.extend(atom(random, b"free", &[1; 30]));
        }
        if !random.chance(6) {
            meta.extend(ilst(random));
        }
        if random.chance(2) {
            let padding = vec![0; random.range(1, 1200) as usize];
            meta.extend(atom(random, b"free", &padding));
        }
        let mut udta = Vec::new();
        if random.chance(6) {
            udta.extend(atom(random, b"name", b"abc"));
        }
        if !random.chance(8) {
            udta.extend(atom(random, b"meta", &meta));
        }
        udtas.extend(atom(random, b"udta", &udta));
    }
    let mut moov = atom(random, b"mvhd", &[0; 100]);
    if random.chance(4) {
        moov.extend(udtas);
        moov.extend(track);
    } else {
        moov.extend(track);
        moov.extend(udtas);
    }
    out.extend(atom(random, b"moov", &moov));
    if !media_first {
        out.extend(atom(random, b"mdat", &[7; 64]));
    }
    out
}

/// Monkey's Audio, WavPack or Musepack: enough of a header to be known by, and tags.
fn ape_family(random: &mut Random) -> (&'static str, Vec<u8>) {
    let families: [(&str, &[u8]); 3] =
        [("APE", b"MAC \x96\x0f\0\0"), ("WavPack", b"wvpk\x20\0\0\0"), ("Musepack", b"MPCKSH\x0f\x08")];
    let (name, magic) = families[random.below(3) as usize];
    let mut out = Vec::new();
    if name != "WavPack" && random.chance(2) {
        out.extend(id3v2(random));
    }
    out.extend_from_slice(magic);
    out.resize(out.len() + 60, 3);
    trailing_tags(random, &mut out);
    (name, out)
}

fn any_file(random: &mut Random) -> (&'static str, &'static str, Vec<u8>) {
    match random.below(9) {
        0 | 1 => ("MPEG", "mp3", mpeg(random)),
        2 => ("AAC", "aac", aac(random)),
        3 => ("FLAC", "flac", flac(random)),
        4 => {
            let (name, bytes) = ogg(random);
            let extension = match name {
                "Vorbis" => "ogg",
                "Opus" => "opus",
                _ => "spx",
            };
            (name, extension, bytes)
        }
        5 => ("WAV", "wav", wav(random)),
        6 => ("AIFF", "aiff", aiff(random)),
        7 => ("MP4", ["m4a", "m4b", "mp4"][random.below(3) as usize], mp4(random)),
        _ => {
            let (name, bytes) = ape_family(random);
            let extension = match name {
                "APE" => "ape",
                "WavPack" => "wv",
                _ => "mpc",
            };
            (name, extension, bytes)
        }
    }
}

#[derive(Default)]
struct Count {
    compared: u32,
    accepted: u32,
    with_pictures: u32,
    panicked: u32,
}

/// Where lofty panics, rattle_lofty has to refuse the file.
fn compare(bytes: &[u8], extension: &str, count: &mut Count, what: &str) {
    let ours = ours(bytes, extension).expect(what);
    let theirs = theirs(bytes, extension);
    count.compared += 1;
    count.panicked += u32::from(theirs.is_err());
    let theirs = theirs.unwrap_or(None);
    if ours != theirs {
        let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        panic!("{what}, .{extension}\nours {ours:?}\ntheirs {theirs:?}\n{hex}");
    }
    if let Some(text) = &ours {
        count.accepted += 1;
        count.with_pictures += u32::from(text.contains("\n  "));
    }
}

fn quiet_panics() {
    std::panic::set_hook(Box::new(|info| {
        if !info.location().is_some_and(|at| at.file().contains("lofty-0.25")) {
            eprintln!("{info}");
        }
    }));
}

#[test]
fn every_format_whole_and_damaged() {
    quiet_panics();
    let seed = 31;
    let cases = std::env::var("CASES").map_or(100_000, |n| n.parse().unwrap());
    let mut random = Random::new(seed);
    let mut counts: BTreeMap<(&str, &str), Count> = BTreeMap::new();
    for case in 0..cases {
        let (name, extension, whole) = any_file(&mut random);
        for round in 0..4 {
            let damaged = if round == 0 { whole.clone() } else { mutate(&mut random, &whole) };
            // Names do not always tell the truth, and matter when the content does not tell.
            let extension = match random.below(20) {
                0 => ["mp3", "aac", "flac", "ogg", "opus", "wav", "m4a"][random.below(7) as usize],
                1 => "jpg",
                _ => extension,
            };
            let kind = if round == 0 { "whole" } else { "damaged" };
            let count = counts.entry((name, kind)).or_default();
            compare(&damaged, extension, count, &format!("case {case}, round {round}, {name}"));
        }
    }
    for ((name, kind), count) in counts {
        println!(
            "{name}, {kind}: seed {seed}, {} compared, {} accepted, {} with pictures, {} lofty panics",
            count.compared, count.accepted, count.with_pictures, count.panicked
        );
    }
}

#[test]
fn written_files_are_the_same() {
    quiet_panics();
    let seed = 32;
    let mut random = Random::new(seed);
    let names = ["MPEG", "FLAC", "MP4"];
    let mut counts = [[0u32; 2]; 3];
    for case in 0..30_000 {
        let which = random.below(3) as usize;
        let mut file = match which {
            0 => mpeg(&mut random),
            1 => flac(&mut random),
            _ => mp4(&mut random),
        };
        // lofty cuts the file at the wrong place where a tag that ends the file gets shorter, and
        // rattle_lofty does not. Nothing here ends in a tag, then.
        if which == 0 {
            file.extend_from_slice(&[0x55; 9]);
        }
        // Twice, so that the second finds what the first left.
        for round in 0..2 {
            let mut pictures = Vec::new();
            for _ in 0..random.below(4) {
                let mut data = image(&mut random);
                data.resize(data.len() + random.below(1500) as usize, 9);
                pictures.push((random.below(23) as u8, random.below(5) as usize, data));
            }
            let ours = ours_writes(&file, which, &pictures);
            let theirs = theirs_writes(&file, which, &pictures);
            let what = format!("case {case}, round {round}, {}", names[which]);
            if ours != theirs {
                let at = match (&ours, &theirs) {
                    (Some(a), Some(b)) => a.iter().zip(b).position(|(a, b)| a != b),
                    _ => None,
                };
                let lens = (ours.as_ref().map(Vec::len), theirs.as_ref().map(Vec::len));
                let hex: String = file.iter().map(|b| format!("{b:02x}")).collect();
                panic!("{what}: lengths {lens:?} of {}, first difference {at:?}\n{hex}", file.len());
            }
            counts[which][0] += 1;
            let Some(written) = ours else {
                break;
            };
            counts[which][1] += 1;
            compare(&written, "mp3", &mut Count::default(), &what);
            file = written;
        }
    }
    for (name, [compared, written]) in names.iter().zip(counts) {
        println!("{name}: seed {seed}, {compared} compared, {written} written");
    }
}
