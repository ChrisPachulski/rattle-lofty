//! Each line: a workload, a library, and the median and every run's nanoseconds for one file.
//!
//! Every library reads the same files from memory. rattle_lofty and lofty read the items, the cover and, where the
//! workload says so, the properties. id3 and metaflac read only tags, and mp4ameta reads both always.

use std::hint::black_box;
use std::io::Cursor;
use std::time::Instant;

const RUNS: usize = 7;

/// With arguments, only the workloads and the libraries whose names have those in them are measured.
fn measure(workload: &str, library: &str, mut call: impl FnMut() -> usize) {
    let wanted = |at: usize, name: &str| std::env::args().nth(at).is_none_or(|part| name.contains(&part));
    if !wanted(1, workload) || !wanted(2, library) {
        return;
    }
    black_box(call());
    let start = Instant::now();
    black_box(call());
    // About 50 ms for each run.
    let times = (50_000_000 / start.elapsed().as_nanos().max(1)).clamp(3, 200_000) as usize;
    let mut runs: Vec<u128> = (0..RUNS)
        .map(|_| {
            let start = Instant::now();
            for _ in 0..times {
                black_box(call());
            }
            start.elapsed().as_nanos() / times as u128
        })
        .collect();
    let all = runs.clone();
    runs.sort();
    println!("{workload} {library} {} {all:?}", runs[RUNS / 2]);
}

const TEXTS: [(&str, &str); 10] = [
    ("TIT2", "A title of some length"),
    ("TPE1", "An artist"),
    ("TALB", "The album that it is on"),
    ("TPE2", "An album artist"),
    ("TCOM", "A composer with a long name"),
    ("TRCK", "3/12"),
    ("TPOS", "1/2"),
    ("TCON", "Rock"),
    ("TDRC", "2021-03-04"),
    ("TXXX", "REPLAYGAIN_TRACK_GAIN\0-6.5 dB"),
];

fn cover(len: usize) -> Vec<u8> {
    let mut out = b"\xff\xd8\xff\xe0".to_vec();
    let mut state = 7u32;
    while out.len() < len {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        out.push((state >> 24) as u8);
    }
    out
}

fn synch(n: usize) -> [u8; 4] {
    [(n >> 21 & 0x7f) as u8, (n >> 14 & 0x7f) as u8, (n >> 7 & 0x7f) as u8, (n & 0x7f) as u8]
}

fn mp3(image: &[u8]) -> Vec<u8> {
    let mut frames = Vec::new();
    let mut frame = |id: &str, content: &[u8]| {
        frames.extend_from_slice(id.as_bytes());
        frames.extend_from_slice(&synch(content.len()));
        frames.extend_from_slice(&[0, 0]);
        frames.extend_from_slice(content);
    };
    for (id, text) in TEXTS {
        frame(id, &[&[3], text.as_bytes()].concat());
    }
    frame("APIC", &[b"\x03image/jpeg\0\x03\0", image].concat());
    let mut out = b"ID3\x04\0\0".to_vec();
    out.extend_from_slice(&synch(frames.len()));
    out.extend(frames);
    for _ in 0..2000 {
        let end = out.len() + 417;
        out.extend_from_slice(b"\xff\xfb\x90\x00");
        out.resize(end, 0x55);
    }
    out
}

fn comments() -> Vec<u8> {
    let mut out = b"\x06\0\0\0vendor\x0a\0\0\0".to_vec();
    let names = ["TITLE", "ARTIST", "ALBUM", "ALBUMARTIST", "COMPOSER", "TRACKNUMBER", "DISCNUMBER", "GENRE", "DATE", "MOOD"];
    for (name, (_, text)) in names.into_iter().zip(TEXTS) {
        let comment = format!("{name}={}", text.replace('\0', " "));
        out.extend_from_slice(&(comment.len() as u32).to_le_bytes());
        out.extend_from_slice(comment.as_bytes());
    }
    out
}

fn flac(image: &[u8]) -> Vec<u8> {
    let mut picture = b"\0\0\0\x03\0\0\0\x0aimage/jpeg\0\0\0\0".to_vec();
    picture.extend_from_slice(&[0; 16]);
    picture.extend_from_slice(&(image.len() as u32).to_be_bytes());
    picture.extend_from_slice(image);
    let mut info = vec![0x10, 0, 0x10, 0, 0, 0, 0, 0, 0, 0, 0x0a, 0xc4, 0x42, 0xf0, 0, 0xa0, 0, 0];
    info.resize(34, 1);
    let mut out = b"fLaC".to_vec();
    for (kind, content) in [(0u8, info), (4, comments()), (0x86, picture)] {
        out.push(kind);
        out.extend_from_slice(&(content.len() as u32).to_be_bytes()[1..]);
        out.extend(content);
    }
    out.resize(out.len() + 800_000, 0x55);
    out
}

fn atom(name: &[u8], body: &[u8]) -> Vec<u8> {
    let mut out = (body.len() as u32 + 8).to_be_bytes().to_vec();
    out.extend_from_slice(name);
    out.extend_from_slice(body);
    out
}

fn m4a(image: &[u8]) -> Vec<u8> {
    let data = |kind: u8, content: &[u8]| atom(b"data", &[&[0, 0, 0, kind, 0, 0, 0, 0], content].concat());
    let mut ilst = Vec::new();
    let names: [&[u8; 4]; 6] = [b"\xa9nam", b"\xa9ART", b"\xa9alb", b"aART", b"\xa9wrt", b"\xa9gen"];
    for (name, (_, text)) in names.into_iter().zip(TEXTS) {
        ilst.extend(atom(name, &data(1, text.as_bytes())));
    }
    ilst.extend(atom(b"\xa9day", &data(1, b"2021-03-04")));
    ilst.extend(atom(b"trkn", &data(0, &[0, 0, 0, 3, 0, 12, 0, 0])));
    ilst.extend(atom(b"covr", &data(13, image)));
    let hdlr = atom(b"hdlr", b"\0\0\0\0\0\0\0\0mdirappl\0\0\0\0\0\0\0\0\0");
    let meta = atom(b"meta", &[&[0; 4], hdlr.as_slice(), &atom(b"ilst", &ilst)].concat());

    let mut esds = vec![0, 0, 0, 0, 3, 0x80, 0x80, 0x80, 34, 0, 1, 0, 4, 0x80, 0x80, 0x80, 20, 0x40, 0x15, 0, 0, 0];
    esds.extend_from_slice(&[0, 1, 0xf4, 0, 0, 1, 0xf4, 0, 5, 0x80, 0x80, 0x80, 2, 0x12, 0x10, 6, 0x80, 0x80, 0x80, 1, 2]);
    let mut entry = vec![0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 16, 0, 0, 0, 0, 0xac, 0x44, 0, 0];
    entry.extend(atom(b"esds", &esds));
    let stsd = atom(b"stsd", &[&[0, 0, 0, 0, 0, 0, 0, 1], atom(b"mp4a", &entry).as_slice()].concat());
    let stts = atom(b"stts", &[0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0x20, 0, 0, 0, 4, 0]);
    let stco = atom(b"stco", &[0; 8]);
    let minf = atom(b"minf", &atom(b"stbl", &[stsd, stts, stco].concat()));
    let mdhd = atom(b"mdhd", &[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xac, 0x44, 0, 0x80, 0, 0, 0x55, 0xc4, 0, 0]);
    let hdlr = atom(b"hdlr", b"\0\0\0\0\0\0\0\0soun\0\0\0\0\0\0\0\0\0\0\0\0\0");
    let mut tkhd = vec![0; 84];
    tkhd[15] = 1;
    let mdia = atom(b"mdia", &[mdhd, hdlr, minf].concat());
    let trak = atom(b"trak", &[atom(b"tkhd", &tkhd), mdia].concat());
    let mut mvhd = vec![0; 100];
    mvhd[14..16].copy_from_slice(&[3, 0xe8]);
    mvhd[18..20].copy_from_slice(&[0xff, 0]);
    let udta = atom(b"udta", &meta);
    let moov = atom(b"moov", &[atom(b"mvhd", &mvhd), trak, udta].concat());
    [atom(b"ftyp", b"M4A \0\0\x02\0isomiso2"), moov, atom(b"mdat", &vec![0x55; 800_000])].concat()
}

fn ogg() -> Vec<u8> {
    let mut first = b"OpusHead\x01\x02\x38\x01\x80\xbb\0\0\0\0\0".to_vec();
    let second = [b"OpusTags".as_slice(), &comments()].concat();
    let mut out = Vec::new();
    let mut page = |samples: u64, content: &[u8]| {
        out.extend_from_slice(b"OggS\0\0");
        out.extend_from_slice(&samples.to_le_bytes());
        out.extend_from_slice(&[9; 12]);
        out.push((content.len() / 255 + 1) as u8);
        out.resize(out.len() + content.len() / 255, 255);
        out.push((content.len() % 255) as u8);
        out.extend_from_slice(content);
    };
    page(0, &first);
    page(0, &second);
    first.resize(4000, 0x55);
    for at in 1..=200 {
        page(at * 960, &first);
    }
    out
}

macro_rules! reader {
    ($name:ident, $lofty:ident) => {
        fn $name(file: &[u8], properties: bool) -> usize {
            use $lofty::config::ParseOptions;
            use $lofty::prelude::*;
            use $lofty::probe::Probe;
            let options = ParseOptions::new().read_properties(properties);
            let probe = Probe::new(Cursor::new(file)).options(options).guess_file_type().unwrap();
            let file = probe.read().unwrap();
            let tag = &file.tags()[0];
            assert!(tag.title().is_some() && tag.track() == Some(3));
            assert!(!properties || file.properties().duration().as_millis() > 0);
            tag.pictures().iter().map(|picture| picture.data().len()).sum()
        }
    };
}
reader!(ours, rattle_lofty);
reader!(theirs, lofty);

fn main() {
    for (size, len) in [("3K", 3_000), ("300K", 300_000)] {
        let image = cover(len);
        for (format, file) in [("mp3", mp3(&image)), ("flac", flac(&image)), ("m4a", m4a(&image)), ("opus", ogg())] {
            if format == "opus" && len > 3_000 {
                continue;
            }
            for (what, properties) in [("tags", false), ("tags+properties", true)] {
                let name = if format == "opus" { format!("opus_{what}") } else { format!("{format}_cover{size}_{what}") };
                let file = file.as_slice();
                assert_eq!(ours(file, properties), theirs(file, properties));
                measure(&name, "rattle_lofty", || ours(black_box(file), properties));
                measure(&name, "lofty", || theirs(black_box(file), properties));
                match (format, properties) {
                    ("mp3", false) => measure(&name, "id3", || {
                        use id3::TagLike;
                        let tag = id3::Tag::read_from2(Cursor::new(black_box(file))).unwrap();
                        assert_eq!(tag.track(), Some(3));
                        tag.pictures().map(|picture| picture.data.len()).sum()
                    }),
                    ("flac", false) => measure(&name, "metaflac", || {
                        let tag = metaflac::Tag::read_from(&mut Cursor::new(black_box(file))).unwrap();
                        assert!(tag.vorbis_comments().unwrap().title().is_some());
                        tag.pictures().map(|picture| picture.data.len()).sum()
                    }),
                    ("m4a", true) => measure(&name, "mp4ameta", || {
                        let tag = mp4ameta::Tag::read_from(&mut Cursor::new(black_box(file))).unwrap();
                        assert_eq!(tag.track_number(), Some(3));
                        tag.artworks().map(|image| image.data.len()).sum()
                    }),
                    _ => {}
                }
            }
        }
    }
}
