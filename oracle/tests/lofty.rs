//! rattle_lofty against lofty 0.25.5, over files built here in every format it reads.

mod names;

use std::collections::BTreeMap;
use std::io::{Cursor, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};

use oracle_lofty::{Random, mutate};

/// What a file holds, as text, or `None` if it is refused. The two crates have the same names, so one
/// macro writes both readers. `Err` is a panic.
macro_rules! reader {
    ($name:ident, $write:ident, $details:ident, $lofty:ident) => {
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

        /// The items of the tags and, if they are asked for, the properties. Ratings are left out.
        fn $details(bytes: &[u8], extension: &str, properties: bool) -> Result<Option<String>, ()> {
            use $lofty::config::ParseOptions;
            use $lofty::file::FileType;
            use $lofty::prelude::*;
            use $lofty::probe::Probe;
            catch_unwind(AssertUnwindSafe(|| {
                let path = std::path::PathBuf::from(format!("a.{extension}"));
                let file_type = FileType::from_path(&path)?;
                let options = ParseOptions::new().read_properties(properties);
                let probe = Probe::with_file_type(Cursor::new(bytes), file_type).options(options);
                let file = probe.read().ok()?;
                let mut out = String::new();
                if properties {
                    let p = file.properties();
                    out += &format!(
                        "{:?} {:?} {:?} {:?} {:?} {:?} {:?}",
                        p.duration(),
                        p.overall_bitrate(),
                        p.audio_bitrate(),
                        p.sample_rate(),
                        p.bit_depth(),
                        p.channels(),
                        p.channel_mask().map(|mask| mask.bits())
                    );
                }
                for tag in file.tags() {
                    out += &format!("\n{:?}", tag.tag_type());
                    for item in tag.items() {
                        if item.key() != ItemKey::Popularimeter {
                            let (lang, about) = (item.lang(), item.description());
                            out += &format!("\n  {:?} {:?} {lang:?} {about:?}", item.key(), item.value());
                        }
                    }
                    out += &format!(
                        "\n  {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?}",
                        tag.title(),
                        tag.artist(),
                        tag.album(),
                        tag.genre(),
                        tag.comment(),
                        tag.track(),
                        tag.track_total(),
                        tag.disk(),
                        tag.disk_total(),
                        tag.date().map(|date| date.to_string())
                    );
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

reader!(ours, ours_writes, our_details, rattle_lofty);
reader!(theirs, theirs_writes, their_details, lofty);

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

fn pick<'a>(random: &mut Random, names: &[&'a str]) -> &'a str {
    names[random.below(names.len() as u64) as usize]
}

/// A text that means something to some item.
fn value(random: &mut Random) -> String {
    const VALUES: &[&str] = &[
        "3/12", " 4 / 9 ", "+7/9", "4/", "/4", "x/2", "12", "0", "4294967296", "(17)(4)Rock", "((quoted)", "(17",
        "(9)", "()", "17", "RX", "CR", "(RX)", "255", "192", "+5", "17)", "2021-03-04", "1", "true", "a\0b", "\0", "4\0RX\0(8)(9)",
        "3\x0012", "\u{a0}5\u{a0}", "1999",
    ];
    let mut out = if random.chance(3) { words(random) } else { pick(random, VALUES).to_owned() };
    if random.chance(6) {
        out.push('\0');
        out += pick(random, VALUES);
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

/// A name that lofty knows, or any text, with its terminator.
fn description(random: &mut Random, encoding: u8) -> Vec<u8> {
    if random.chance(3) {
        return terminated(random, encoding);
    }
    let name = pick(random, names::ID3V2);
    let mut out = encoded(random, encoding, name);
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
            out.extend(description(random, encoding));
            let text = value(random);
            out.extend(encoded(random, encoding, &text));
        }
        "COMM" | "USLT" | "COM" | "ULT" => {
            out.push(encoding);
            out.extend_from_slice(b"eng");
            out.extend(terminated(random, encoding));
            let text = value(random);
            out.extend(encoded(random, encoding, &text));
        }
        "TIPL" | "TMCL" | "IPLS" | "IPL" => {
            out.push(encoding);
            for at in 0..random.below(5) {
                if at % 2 == 0 && !random.chance(3) {
                    let role = pick(random, &["producer", "arranger", "engineer", "DJ-mix", "mix", "Mix"]);
                    out.extend(encoded(random, encoding, role));
                    out.extend_from_slice(if encoding == 1 || encoding == 2 { &[0, 0] } else { &[0] });
                } else {
                    out.extend(terminated(random, encoding));
                }
            }
        }
        "UFID" | "UFI" if random.chance(2) => {
            out.extend_from_slice(b"http://musicbrainz.org\0");
            out.extend_from_slice(value(random).as_bytes());
        }
        "TDAT" | "TIME" => {
            out.push(encoding);
            let text = pick(random, &["0304", "1231", "+1+2", "5", "ab12", "9999", "300"]);
            out.extend(encoded(random, encoding, text));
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
            let dates = ["2021", "2021-03-04", "2021-03-04T05:06:07", "20210304", "", "202", "x", "2021-3", "2021-13-04", "0000", "2021-03-04T25", " 2021"];
            let date = dates[random.below(12) as usize];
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
        "WOAR" | "WAR" | "WCOM" | "WCOP" | "WOAF" | "WOAS" | "WPUB" | "WFED" => out.extend(terminated(random, 0)),
        "MCDI" | "GEOB" | "XYZW" | "MCI" => out.extend(random_bytes(random, 20)),
        // The rest are text.
        _ => {
            out.push(encoding);
            let text = value(random);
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
    const MORE: &[&str] = &[
        "TPOS", "MVIN", "TDAT", "TIME", "TDRL", "TDTG", "WCOM", "WCOP", "WOAF", "WOAS", "WPUB", "WFED", "TCON", "TRCK",
    ];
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
    let id = match random.below(6) {
        0 | 1 => "APIC",
        2 | 3 => LONG[random.below(29) as usize],
        4 => pick(random, MORE),
        _ => {
            let name = pick(random, names::ID3V2);
            if name.len() == 4 { name } else { "TIT3" }
        }
    };
    let mut content = frame_content(random, id, version);
    let mut flags = 0u16;
    let mut extra = Vec::new();
    let before = content.len();
    let mut original = before;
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
            let packed = zlib(random, &content);
            // lofty goes on inside such a frame if it holds more than one chunk and has something after its last field.
            // after_a_long_packed_frame has that. Frames without a last field may be longer.
            let chunk = if unsynchronised { 4_000 } else { 32_768 };
            if packed.len() > chunk && !["APIC", "MCDI"].contains(&id) {
                content.truncate(before);
                original = before;
                content = zlib(random, &content);
            } else {
                content = packed;
            }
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
        let keys = ["Title", "Cover Art (Front)", "Artist", "Track", "Disc", "TRACK", "ID3", "x"];
        let known = if random.chance(8) { 8 } else { 6 };
        let key = if random.chance(2) { pick(random, names::APE) } else { keys[random.below(known) as usize] };
        let (kind, value) = if key.starts_with("Cover") {
            let mut value = b"cover.jpg\0".to_vec();
            value.extend(image(random));
            (1u32, value)
        } else {
            ([0, 0, 0, 2, 1][random.below(5) as usize], value(random).into_bytes())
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
        for (at, size) in [(33, 30), (63, 30), (97, 30)] {
            let text = value(random);
            let text = encoded(random, 0, &text);
            let count = text.len().min(size);
            tag[at..at + count].copy_from_slice(&text[..count]);
        }
        tag[93..97].copy_from_slice(pick(random, &["1999", "199\0", "+199", "0000", "ab12"]).as_bytes());
        tag[125] = random.below(2) as u8;
        tag[126] = random.below(4) as u8;
        tag[127] = random.next() as u8;
        out.extend(tag);
    }
}

fn mpeg_len(header: u32) -> usize {
    const RATES: [[[u32; 15]; 3]; 2] = [
        [
            [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320],
            [0, 32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384],
            [0, 32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448],
        ],
        [
            [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
            [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
            [0, 32, 48, 56, 64, 80, 96, 112, 128, 144, 160, 176, 192, 224, 256],
        ],
    ];
    let (version, layer) = (header >> 19 & 3, header >> 17 & 3);
    let later = usize::from(version != 3);
    let bitrate = RATES[later][layer as usize - 1][(header >> 12 & 15) as usize];
    let rate = [44100, 48000, 32000][(header >> 10 & 3) as usize] >> [2, 0, 1, 0][version as usize];
    let samples = [[1152, 1152, 384], [576, 1152, 384]][later][layer as usize - 1];
    let padding = (header >> 9 & 1) * if layer == 3 { 4 } else { 1 };
    (samples * bitrate * 125 / rate + padding) as usize
}

/// What the first frame may say of all of them.
fn vbr_header(random: &mut Random) -> Vec<u8> {
    let frames = [0, 1, 7, random.below(100_000) as u32][random.below(4) as usize];
    let size = [0, 5000, random.next() as u32][random.below(3) as usize];
    let mut out = pick(random, &["Xing", "Info", "VBRI"]).as_bytes().to_vec();
    if out == b"VBRI" {
        out.extend_from_slice(&[0, 1, 0, 0, 0, 100]);
        out.extend_from_slice(&size.to_be_bytes());
        out.extend_from_slice(&frames.to_be_bytes());
    } else {
        out.extend_from_slice(&[0, 0, 0, [3, 15, 1, 2][random.below(4) as usize]]);
        out.extend_from_slice(&frames.to_be_bytes());
        out.extend_from_slice(&size.to_be_bytes());
    }
    out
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
    // Version, layer, bitrate, sample rate, padding and channels of any kind.
    let version = [0u32, 2, 3, 3][random.below(4) as usize];
    let layer = random.range(1, 3) as u32;
    let bitrate = random.range(1, 14) as u32;
    let rate = random.below(3) as u32;
    let mut header = 0xffe0_0000 | version << 19 | layer << 17 | 1 << 16 | bitrate << 12 | rate << 10;
    header |= random.below(2) as u32 * 512 | (random.next() as u32 & 0xff);
    let len = mpeg_len(header);
    for at in 0..random.below(6) {
        let start = out.len();
        out.extend_from_slice(&header.to_be_bytes());
        let mut content = vec![random.below(3) as u8 * 0x55; len.max(4) - 4];
        if at == 0 && random.chance(2) {
            let place = match (version, header >> 6 & 3) {
                (3, 3) => 17,
                (3, _) => 32,
                (_, 3) => 9,
                _ => 17,
            };
            let info = vbr_header(random);
            let info = &info[..info.len().min(content.len().saturating_sub(place))];
            if !info.is_empty() {
                content[place..place + info.len()].copy_from_slice(info);
            }
        }
        out.extend(content);
        out.truncate(start + len.max(4));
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
    let index = if random.chance(30) { 15 } else { random.below(15) as u8 };
    let channels = random.below(8) as u8;
    for _ in 0..random.below(7) {
        let len = random.range(20, 900) as usize;
        let kind = if protected { 0xf0 } else { 0xf1 };
        let mut frame = vec![0xff, kind, 0x40 | index << 2 | channels >> 2, channels << 6];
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
        let comment = match random.below(12) {
            0 | 1 => {
                let picture = flac_picture(random);
                let key = ["METADATA_BLOCK_PICTURE=", "metadata_block_picture="];
                let text = data_encoding::BASE64.encode(&picture);
                format!("{}{text}", key[random.below(2) as usize]).into_bytes()
            }
            2 => format!("COVERART={}", data_encoding::BASE64.encode(&image(random))).into_bytes(),
            3 => b"no equals sign".to_vec(),
            4 => b"TITLE=\xff\xfe".to_vec(),
            5 => format!("TRACKNUMBER={}", words(random)).into_bytes(),
            6 | 7 => {
                let key = ["TRACKNUMBER", "tracknumber", "DISCNUMBER", "DiscNumber"][random.below(4) as usize];
                let (at, all) = (random.below(20), random.below(20));
                match random.below(8) {
                    0 => format!("{key}={at}"),
                    1 => format!("{key}=0{at}/{all}"),
                    2 => format!("{key}=+{at}/+{all}"),
                    3 => format!("{key}=/{all}"),
                    4 => format!("{key}={at}/"),
                    5 => format!("{key}=4294967296/{all}/2"),
                    6 => format!("{key}=-{at}/x"),
                    _ => format!("{key}={at}/{all}"),
                }
                .into_bytes()
            }
            _ => {
                let keys = [
                    "TITLE", "title", "Artist", "ALBUM", "DATE", "YEAR", "GENRE", "COMMENT", "DESCRIPTION", "TRACKTOTAL",
                    "TOTALTRACKS", "DISCTOTAL", "TOTALDISCS", "ENCODER", "ALBUMARTIST", "ISRC", "no such key",
                    "KE~Y", "TITLE ",
                ];
                let value = match random.below(4) {
                    0 => "2021-03-04T05".to_owned(),
                    1 => random.below(3000).to_string(),
                    _ => words(random),
                };
                let nulls = ["", "\0", "\0\0"][random.below(3) as usize];
                format!("{}={value}{nulls}", keys[random.below(19) as usize]).into_bytes()
            }
        };
        out.extend_from_slice(&(comment.len() as u32).to_le_bytes());
        out.extend(comment);
    }
    out
}

fn flac(random: &mut Random) -> Vec<u8> {
    let mut out = if random.chance(5) { id3v2(random) } else { Vec::new() };
    out.extend_from_slice(b"fLaC");
    let mut info = vec![0x11; 34];
    if random.chance(2) {
        info = random.bytes(34);
        info[13] &= 0xf0;
        info[14] = 0;
    }
    let mut blocks = vec![(0u8, info)];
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
    let mut samples = 0;
    while at < segments.len() {
        // The first packet has a page to itself, as the format asks.
        let count = if at == 0 { 1 } else { random.range(1, 255) as usize };
        let page = &segments[at..(at + count).min(segments.len())];
        out.extend_from_slice(b"OggS\0");
        out.push(if at == 0 { 2 } else { 0 });
        samples += random.below(3) * random.below(300_000);
        let shown = if random.chance(200) { random.next() } else { samples };
        out.extend_from_slice(&shown.to_le_bytes());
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
            if random.chance(2) {
                first[11] = random.below(9) as u8;
                first[12..16].copy_from_slice(&(random.below(100_000) as u32).to_le_bytes());
                first[20..24].copy_from_slice(&(random.below(300_000) as i32 - 9000).to_le_bytes());
            }
            ("Vorbis", first, b"\x03vorbis")
        }
        1 => {
            let mut first = b"OpusHead\x01\x02\0\0\x80\xbb\0\0\0\0\0".to_vec();
            if random.chance(2) {
                first[9] = random.below(10) as u8;
                first[10] = random.next() as u8;
                first[18] = random.below(3) as u8;
            }
            ("Opus", first, b"OpusTags")
        }
        _ => {
            let mut first = b"Speex   1.2".to_vec();
            first.resize(80, 0);
            first[28] = random.below(2) as u8;
            first[36..40].copy_from_slice(&(random.below(50_000) as u32).to_le_bytes());
            first[48] = 1 + random.below(2) as u8;
            if random.chance(2) {
                first[52..56].copy_from_slice(&(random.below(50_000) as i32 - 9000).to_le_bytes());
            }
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

fn wav_format(random: &mut Random) -> Vec<u8> {
    let kind = [1u16, 3, 0xfffe, 0x55][random.below(4) as usize];
    let channels = [1u16, 2, 6, 0][if random.chance(9) { 3 } else { random.below(3) as usize }];
    let bits = [8u16, 16, 24, 32, 0, 12][if random.chance(9) { 5 } else { random.below(5) as usize }];
    let rate = any_rate(random);
    let speed = if random.chance(4) { 0 } else { small(random) };
    let mut out = kind.to_le_bytes().to_vec();
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&speed.to_le_bytes());
    out.extend_from_slice(&(channels * bits / 8).to_le_bytes());
    out.extend_from_slice(&bits.to_le_bytes());
    if kind == 0xfffe {
        out.extend_from_slice(&[22, 0, [0, 20][random.below(2) as usize], 0, 3, 0, 0, 0]);
        out.extend_from_slice(&[[1, 3, 6][random.below(3) as usize], 0]);
        out.resize(if random.chance(9) { 30 } else { 40 }, 0);
    }
    out
}

fn wav(random: &mut Random) -> Vec<u8> {
    let mut body = b"WAVE".to_vec();
    let format = wav_format(random);
    if !random.chance(20) {
        body.extend(chunk(random, false, b"fmt ", &format));
    }
    if random.chance(3) {
        let count = small(random).to_le_bytes();
        body.extend(chunk(random, false, b"fact", &count));
    }
    for _ in 0..random.below(5) {
        let next = match random.below(5) {
            0 => {
                let mut list = if random.chance(5) { b"adtl".to_vec() } else { b"INFO".to_vec() };
                for _ in 0..random.below(4) {
                    let mut text = value(random).into_bytes();
                    text.push(0);
                    let name = if random.chance(6) { "IXYZ" } else { pick(random, names::RIFF) };
                    let name: &[u8; 4] = name.as_bytes().try_into().unwrap();
                    list.extend(chunk(random, false, name, &text));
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

fn aiff_sound(random: &mut Random) -> Vec<u8> {
    let mut out = vec![0, if random.chance(9) { 0 } else { random.below(9) as u8 }];
    out.extend_from_slice(&small(random).to_be_bytes());
    out.extend_from_slice(&[0, [8, 16, 24][random.below(3) as usize]]);
    let rates: [[u8; 5]; 8] = [
        [0x40, 0x0e, 0xac, 0x44, 0],
        [0x40, 0x0e, 0xbb, 0x80, 0],
        [0x40, 0x0b, 0xfa, 0, 0],
        [0x40, 0x0e, 0xac, 0x44, 0x80],
        [0x3f, 0xfe, 0x80, 0, 0],
        [0x7f, 0xff, 0x80, 0, 0],
        [0xc0, 0x0e, 0xac, 0x44, 0],
        [0, 0, 0, 0, 0],
    ];
    let known = if random.chance(3) { 8 } else { 3 };
    out.extend_from_slice(&rates[random.below(known) as usize]);
    out.extend_from_slice(&[0; 5]);
    if random.chance(2) {
        out.extend_from_slice(pick(random, &["NONE", "sowt", "fl32", "abcd", "abcd"]).as_bytes());
        let text = words(random);
        out.push(text.len() as u8);
        out.extend_from_slice(text.as_bytes());
    }
    out
}

fn aiff(random: &mut Random) -> Vec<u8> {
    let mut body = if random.chance(2) { b"AIFF".to_vec() } else { b"AIFC".to_vec() };
    let sound = aiff_sound(random);
    if !random.chance(20) {
        body.extend(chunk(random, true, b"COMM", &sound));
    }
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
                    let text = value(random);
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

fn ilst_value(random: &mut Random) -> Vec<u8> {
    let text = value(random);
    if random.chance(6) {
        let mut units: Vec<u8> = Vec::new();
        for unit in text.encode_utf16() {
            units.extend_from_slice(&unit.to_be_bytes());
        }
        return data_atom(random, 2, &units);
    }
    data_atom(random, 1, text.as_bytes())
}

/// The atoms of an audio track that say how it sounds.
fn sound_atoms(random: &mut Random) -> Vec<u8> {
    let rate = any_rate(random);
    let long = random.chance(4);
    let mut time = vec![u8::from(long), 0, 0, 0];
    time.resize(if long { 20 } else { 12 }, 0);
    time.extend_from_slice(&rate.to_be_bytes());
    if long {
        time.extend_from_slice(&[0; 4]);
    }
    time.extend_from_slice(&small(random).to_be_bytes());
    let mut out = atom(random, b"mdhd", &time);
    let kind = if random.chance(9) { b"vide" } else { b"soun" };
    out.extend(atom(random, b"hdlr", &[b"\0\0\0\0\0\0\0\0", kind.as_slice(), &[0; 13]].concat()));

    let mut entry = vec![0; 8];
    let version = if random.chance(9) { 3 } else { [0, 0, 1, 2][random.below(4) as usize] };
    entry.extend_from_slice(&[0, version, 0, 0, 0, 0, 0, 0, 0, random.below(7) as u8, 0, 16, 0, 0, 0, 0]);
    entry.extend_from_slice(&(44100u32 << 16).to_be_bytes());
    if version == 1 {
        entry.resize(entry.len() + 16, 0);
    } else if version == 2 {
        entry.resize(entry.len() + 36, 0);
    }
    let name: &[u8; 4] = [b"mp4a", b"alac", b"fLaC", b"drms"][random.below(4) as usize];
    match name {
        b"mp4a" => {
            let object = if random.chance(3) { 31u8 } else { random.below(31) as u8 };
            let second = random.next() as u8;
            let mut info = vec![object << 3 | random.below(8) as u8, second];
            info.extend(random_bytes(random, 20));
            let mut esds = vec![0, 0, 0, 0, 3, 0x80, 0x80, 0x80, 34, 0, 1, 0, 4, 0x80, 20, 0x40];
            esds.extend_from_slice(&[0x15, 0, 0, 0, 0, 1, 0x77, 0]);
            esds.extend_from_slice(&[0, 128_000u32, 64_500][random.below(3) as usize].to_be_bytes());
            esds.extend_from_slice(&[[5, 5, 5, 6][random.below(4) as usize], info.len() as u8]);
            esds.extend(info);
            entry.extend(atom(random, b"esds", &esds));
        }
        b"alac" => {
            let mut alac = vec![0; 4];
            alac.extend_from_slice(&[0, 0, 16, 0, 0, 16, 40, 10, 14, 2, 0, 255, 0, 0, 0, 0]);
            alac.extend_from_slice(&(random.below(2_000_000) as u32).to_be_bytes());
            alac.extend_from_slice(&rate.to_be_bytes());
            entry.extend(atom(random, b"alac", &alac));
        }
        b"fLaC" => {
            let mut info = vec![0, 0, 0, 0, 0x80, 0, 0, 34];
            info.extend(random.bytes(34));
            entry.extend(atom(random, b"dfLa", &info));
        }
        _ => {}
    }
    let count = random.range(1, 2) as u8;
    let mut stsd = vec![0, 0, 0, 0, 0, 0, 0, count];
    stsd.extend(atom(random, name, &entry));
    let mut stbl = atom(random, b"stsd", &stsd);
    if !random.chance(4) {
        let entries = random.below(3) as u32;
        let mut stts = vec![0; 4];
        stts.extend_from_slice(&entries.to_be_bytes());
        for _ in 0..entries {
            stts.extend_from_slice(&small(random).to_be_bytes());
            stts.extend_from_slice(&[0, 0, [0, 4][random.below(2) as usize], [0, 1][random.below(2) as usize]]);
        }
        stbl.extend(atom(random, b"stts", &stts));
    }
    stbl
        .splice(0..0, if random.chance(5) { atom(random, b"free", &[0; 5]) } else { Vec::new() });
    let stbl = atom(random, b"stbl", &stbl);
    out.extend(atom(random, b"minf", &stbl));
    out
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
                let any = pick(random, names::ILST);
                let (mean, name) = any.strip_prefix("----:").and_then(|name| name.split_once(':')).unwrap_or(("a", "LABEL"));
                let mut free = atom(random, b"mean", &[b"\0\0\0\0", mean.as_bytes()].concat());
                free.extend(atom(random, b"name", &[b"\0\0\0\0", name.as_bytes()].concat()));
                for _ in 0..random.range(1, 2) {
                    free.extend(ilst_value(random));
                }
                atom(random, b"----", &free)
            }
            4 => {
                let name: [&[u8; 4]; 9] =
                    [b"trkn", b"disk", b"gnre", b"cpil", b"pgap", b"pcst", b"rtng", b"tmpo", b"plID"];
                let name = name[random.below(9) as usize];
                let kinds: &[u8] = &[0, 0, 0, 21, 22];
                let kind = kinds[random.below(5) as usize];
                let mut body = Vec::new();
                for _ in 0..random.range(1, 2) {
                    let size = if name == b"trkn" || name == b"disk" { random.range(5, 8) } else { random.below(6) };
                    let bytes: Vec<u8> = (0..size).map(|at| if at % 2 == 1 { random.below(6) as u8 } else { 0 }).collect();
                    body.extend(data_atom(random, kind, &bytes));
                }
                atom(random, name, &body)
            }
            _ => {
                let name: Vec<u8> = loop {
                    let name = pick(random, names::ILST);
                    if name.chars().count() == 4 {
                        break name.chars().map(|letter| letter as u8).collect();
                    }
                };
                let name: &[u8; 4] = name.as_slice().try_into().unwrap();
                let mut body = ilst_value(random);
                if random.chance(4) {
                    body.extend(ilst_value(random));
                }
                atom(random, name, &body)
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
    for name in [b"stbl", b"minf"] {
        track = atom(random, name, &track);
    }
    if random.chance(4) {
        track = atom(random, b"mdia", &track);
        track = atom(random, b"trak", &track);
    } else {
        let mut media = sound_atoms(random);
        if random.chance(4) {
            media.extend(&track);
        }
        let media = atom(random, b"mdia", &media);
        track = atom(random, b"trak", &media);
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
    let name = ["APE", "WavPack", "Musepack"][random.below(3) as usize];
    let mut out = Vec::new();
    if name != "WavPack" && random.chance(2) {
        out.extend(id3v2(random));
    }
    match name {
        "APE" => out.extend(monkeys_audio(random)),
        "WavPack" => {
            for _ in 0..random.below(4) {
                out.extend(wavpack_block(random));
            }
            out.resize(out.len() + 40, 0);
        }
        _ => out.extend(musepack(random)),
    }
    trailing_tags(random, &mut out);
    (name, out)
}

fn small(random: &mut Random) -> u32 {
    match random.below(6) {
        0 => 0,
        1 => 1,
        2 => random.next() as u32,
        _ => random.below(5000) as u32,
    }
}

fn any_rate(random: &mut Random) -> u32 {
    [44100, 48000, 8000, 96000, 1, 0][random.below(6) as usize]
}

fn monkeys_audio(random: &mut Random) -> Vec<u8> {
    let version = [3990u16, 3980, 3979, 3950, 3900, 3800, 3700][random.below(7) as usize];
    let mut out = b"MAC ".to_vec();
    out.extend_from_slice(&version.to_le_bytes());
    let channels = [1u16, 2, 2, 0, 33][random.below(5) as usize];
    let rate = any_rate(random);
    if version >= 3980 {
        let size = [52u32, 52, 60, 0][random.below(4) as usize];
        out.extend_from_slice(&[0, 0]);
        out.extend_from_slice(&size.to_le_bytes());
        out.resize(out.len() + 40 + size.saturating_sub(52) as usize, 0);
        out.extend_from_slice(&[0xd0, 7, 0, 0]);
        for _ in 0..3 {
            out.extend_from_slice(&small(random).to_le_bytes());
        }
        out.extend_from_slice(&[[8u8, 16, 24][random.below(3) as usize], 0]);
        out.extend_from_slice(&channels.to_le_bytes());
        out.extend_from_slice(&rate.to_le_bytes());
    } else {
        let level = [1000u16, 4000, 5000][random.below(3) as usize];
        out.extend_from_slice(&level.to_le_bytes());
        out.extend_from_slice(&(random.below(16) as u16).to_le_bytes());
        out.extend_from_slice(&channels.to_le_bytes());
        out.extend_from_slice(&rate.to_le_bytes());
        out.extend_from_slice(&[0; 8]);
        out.extend_from_slice(&small(random).to_le_bytes());
        out.extend_from_slice(&small(random).to_le_bytes());
    }
    out.resize(out.len() + random.below(3000) as usize, 3);
    out
}

fn wavpack_block(random: &mut Random) -> Vec<u8> {
    let mut content = Vec::new();
    for _ in 0..random.below(4) {
        let id = [0x27u8, 0x0e, 0x0d, 0x0a][random.below(4) as usize];
        let mut data = random_bytes(random, 9);
        if id == 0x0e && !data.is_empty() {
            data[0] %= 33;
        }
        let odd = data.len() % 2 == 1;
        if odd {
            data.push(0);
        }
        let large = random.chance(4);
        content.push(id | if odd { 0x40 } else { 0 } | if large { 0x80 } else { 0 });
        content.push((data.len() / 2) as u8);
        if large {
            content.extend_from_slice(&[0, 0]);
        }
        content.extend(data);
    }
    let rate = if random.chance(3) { 15 } else { random.below(16) as u32 };
    let mut flags = rate << 23 | random.below(4) as u32 | (random.below(32) as u32) << 13;
    for bit in [0x800, 0x1000, 4, 8] {
        if random.chance(2) {
            flags |= bit;
        }
    }
    if random.chance(6) {
        flags |= 0x8000_0000;
    }
    let version = [0x402u16, 0x410, 0x407, 0x401, 0x411][random.below(5) as usize];
    let total = if random.chance(8) { u32::MAX } else { small(random) };
    let mut out = b"wvpk".to_vec();
    out.extend_from_slice(&(content.len() as u32 + 24).to_le_bytes());
    out.extend_from_slice(&version.to_le_bytes());
    out.extend_from_slice(&[0, 0]);
    out.extend_from_slice(&total.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&small(random).to_le_bytes());
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend(content);
    out
}

fn musepack(random: &mut Random) -> Vec<u8> {
    let mut out = Vec::new();
    match random.below(3) {
        0 => {
            out.extend_from_slice(b"MPCK");
            for _ in 0..random.below(5) {
                let key = pick(random, &["SH", "RG", "EI", "AP", "SO", "SE", "AP"]);
                let content = match key {
                    "SH" => {
                        let mut content = vec![0, 0, 0, 0, 8];
                        for most in [3_000_000, 500] {
                            let count = random.below(most);
                            for shift in [21, 14, 7] {
                                if count >> shift != 0 {
                                    content.push((count >> shift) as u8 | 0x80);
                                }
                            }
                            content.push(count as u8 & 0x7f);
                        }
                        content.extend(random.bytes(2));
                        content
                    }
                    "RG" => random.bytes(9),
                    "EI" => random.bytes(4),
                    _ => random_bytes(random, 120),
                };
                out.extend_from_slice(key.as_bytes());
                out.push(content.len() as u8 + 3);
                out.extend(content);
            }
        }
        1 => {
            out.extend_from_slice(b"MP+\x07");
            out.extend_from_slice(&small(random).to_le_bytes());
            out.extend(random.bytes(17));
            // No more samples in the last frame than it can have, most of the time.
            let at = out.len() - 2;
            if random.chance(2) {
                out[at] &= 0xbf;
            }
        }
        _ => {
            let version = random.range(3, 7) as u32;
            let first = (random.next() as u32 & 0xffe0_07ff) | version << 11;
            out.extend_from_slice(&first.to_le_bytes());
            out.extend_from_slice(&(random.next() as u32 >> random.below(32)).to_le_bytes());
        }
    }
    out.resize(out.len() + random.below(300) as usize, 3);
    out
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

/// Where lofty gives no answer, rattle_lofty has to refuse the file.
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

/// SEED=5 makes other files.
fn seed(usual: u64) -> u64 {
    std::env::var("SEED").map_or(usual, |n| n.parse().unwrap())
}

fn quiet() {
    std::panic::set_hook(Box::new(|info| {
        // VERBOSE=1 shows everything.
        if std::env::var("VERBOSE").is_ok() || !info.location().is_some_and(|at| at.file().contains("lofty-0.25")) {
            eprintln!("{info}");
        }
    }));
}

#[test]
fn every_format_whole_and_damaged() {
    quiet();
    let seed = seed(31);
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
            "{name}, {kind}: seed {seed}, {} compared, {} accepted, {} with pictures, {} without an answer from lofty",
            count.compared, count.accepted, count.with_pictures, count.panicked
        );
    }
}

/// What `any_file` calls the formats that this crate reads items and properties of. FORMATS=FLAC,Opus chooses some.
const DETAILED: [&str; 12] = [
    "MPEG", "AAC", "FLAC", "Vorbis", "Opus", "Speex", "WAV", "AIFF", "MP4", "APE", "WavPack", "Musepack",
];

#[test]
fn every_item_and_property() {
    quiet();
    let chosen = std::env::var("FORMATS").unwrap_or(DETAILED.join(","));
    let seed = seed(33);
    let cases = std::env::var("CASES").map_or(100_000, |n| n.parse().unwrap());
    let mut random = Random::new(seed);
    let mut counts: BTreeMap<(&str, &str), [u32; 4]> = BTreeMap::new();
    for case in 0..cases {
        let (name, extension, whole) = any_file(&mut random);
        if !chosen.split(',').any(|one| one == name) {
            continue;
        }
        for round in 0..4 {
            let file = if round == 0 { whole.clone() } else { mutate(&mut random, &whole) };
            let count = counts.entry((name, if round == 0 { "whole" } else { "damaged" })).or_default();
            for properties in [true, false] {
                let ours = our_details(&file, extension, properties).expect("no panic");
                let theirs = their_details(&file, extension, properties);
                count[0] += 1;
                // Without an answer from lofty there is nothing to compare.
                let Ok(theirs) = theirs else {
                    count[3] += 1;
                    continue;
                };
                if ours != theirs {
                    let hex: String = file.iter().map(|b| format!("{b:02x}")).collect();
                    let show = |text: &Option<String>| text.clone().unwrap_or("refused".into());
                    panic!(
                        "case {case}, round {round}, {name}, properties {properties}\nours {}\ntheirs {}\n{hex}",
                        show(&ours),
                        show(&theirs)
                    );
                }
                if let Some(text) = ours {
                    count[1] += 1;
                    count[2] += u32::from(text.contains("Text("));
                }
            }
        }
    }
    for ((name, kind), [compared, accepted, with_items, panicked]) in counts {
        println!(
            "{name}, {kind}: seed {seed}, {compared} compared, {accepted} accepted, {with_items} with items, {panicked} without an answer from lofty"
        );
    }
}

/// The frame after a long compressed one is found here. lofty looks for it inside the long one.
#[test]
fn after_a_long_packed_frame() {
    quiet();
    let mut random = Random::new(34);
    let link: Vec<u8> = b"https://a.b\0".iter().copied().chain((0..70_000).map(|_| random.next() as u8)).collect();
    let packed = zlib(&mut random, &link);
    assert!(packed.len() > 32_768);
    let mut frames = b"WOAF".to_vec();
    frames.extend_from_slice(&synch(packed.len() + 4));
    frames.extend_from_slice(&[0, 0x09]);
    frames.extend_from_slice(&synch(link.len()));
    frames.extend(packed);
    frames.extend_from_slice(b"TIT2");
    frames.extend_from_slice(&synch(6));
    frames.extend_from_slice(b"\0\0\x03Title");
    let mut file = b"ID3\x04\0\0".to_vec();
    file.extend_from_slice(&synch(frames.len()));
    file.extend(frames);
    for _ in 0..3 {
        let end = file.len() + 417;
        file.extend_from_slice(b"\xff\xfb\x90\x00");
        file.resize(end, 0);
    }
    let has_title = |text: Option<String>| text.is_some_and(|text| text.contains("Title"));
    assert!(has_title(our_details(&file, "mp3", true).expect("no panic")));
    assert!(!has_title(their_details(&file, "mp3", true).unwrap_or(None)));
}

#[test]
fn written_files_are_the_same() {
    quiet();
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
