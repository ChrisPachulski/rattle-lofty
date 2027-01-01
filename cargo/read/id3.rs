// Written by twins.pl from src/read/id3.rt: change that one.
//! ID3v2 tags, and the ID3v1 tag at the end of a file.
//!
//! Every frame is read far enough to refuse what lofty refuses, because one bad frame makes it give up on the file.

use crate::error::{Result, invalid};
use crate::picture::{MimeType, Picture, PictureType};
use crate::read::bytes::{byte, decimal, part, parse_u32, rest, same, starts_with, u32_be, unsynch};
use crate::read::genres::genre;
use crate::read::stream::{Input, Memory, Source, read_available, read_exact, read_vec};
use crate::read::text::{
    Decoded, Encoding, decode, latin1_decode, pieces, text_of, utf16_decode, utf16_decode_marked, utf8_decode,
    without_end_nulls,
};
use crate::read::time::Timestamp;
use crate::tag::{ItemKey, ItemValue, Tag, TagItem, TagType};

/// How many bytes lofty takes at once where it undoes unsynchronisation.
const CHUNK: usize = 8192;
/// How many bytes it takes at once where it decompresses.
const PACKED_CHUNK: usize = 32768;
/// How deep chapters may lie in chapters.
const MAX_DEPTH: usize = 32;
/// No file that is read in one piece has so many frames.
const MAX_FRAMES: u32 = 1 << 26;

#[derive(Clone, Copy)]
pub struct Header {
    version: u8,
    unsynchronisation: bool,
    pub footer: bool,
    /// Without this header.
    pub size: u32,
    extended_size: u32,
}

impl Header {
    /// Reads the header that is here.
    pub fn read<S: Source>(input: &mut Input<S>) -> Result<Header> {
        let mut header = [0u8; 10];
        read_exact(input, header.as_mut_slice())?;
        let bytes = header.as_slice();
        if !starts_with(bytes, b"ID3") {
            return invalid("no ID3v2 tag");
        }
        let (version, flags) = (byte(bytes, 3), byte(bytes, 5));
        if version < 2 || version > 4 {
            return invalid("unknown ID3v2 version");
        }
        // Compression of the whole tag, which ID3v2.2 left undefined.
        if version == 2 && flags & 0x40 != 0 {
            return invalid("compressed ID3v2.2 tag");
        }
        let unsynchronisation = flags & 0x80 != 0;
        let size = unsynch(u32_be(bytes, 6).unwrap_or(0));
        let mut extended_size = 0;
        if version > 2 && flags & 0x40 != 0 {
            extended_size = read_extended_header(input, version, unsynchronisation)?;
            if extended_size >= size {
                return invalid("ID3v2 extended header has a bad size");
            }
        }
        Ok(Header { version, unsynchronisation, footer: version > 2 && flags & 0x10 != 0, size, extended_size })
    }

    /// The size with this header, as lofty counts it.
    pub fn full_size(&self) -> u64 {
        self.size as u64 + 10 + self.extended_size as u64 + if self.footer { 10 } else { 0 }
    }
}

/// Steps over an extended header and gives its size.
fn read_extended_header<S: Source>(input: &mut Input<S>, version: u8, unsynchronisation: bool) -> Result<u32> {
    let start = input.position();
    let mut bytes = read_available(input, CHUNK as u64);
    if version == 3 && unsynchronisation {
        // lofty goes on after the whole chunk here, wherever the header ends.
        bytes = synchronised(bytes.as_slice());
    }
    let bytes = bytes.as_slice();
    let Some(size) = u32_be(bytes, 0) else {
        return invalid("failed to fill whole buffer");
    };
    let size = if version == 4 { unsynch(size) } else { size };
    if size < 6 {
        return invalid("ID3v2 extended header has a bad size");
    }
    let flags = byte(bytes, 5);
    let mut end = 6;
    if flags & 0x20 != 0 {
        end += 6;
    }
    if flags & 0x10 != 0 {
        end += 2;
    }
    if bytes.len() < end {
        return invalid("failed to fill whole buffer");
    }
    if !(version == 3 && unsynchronisation) {
        input.seek(start.saturating_add(end as u64));
    }
    Ok(size)
}

/// Drops the zero that unsynchronisation puts after each 0xff.
fn synchronised(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut after_ff = false;
    for &byte in data {
        if after_ff && byte == 0 {
            after_ff = false;
            continue;
        }
        out.push(byte);
        after_ff = byte == 0xff;
    }
    out
}

/// What a frame's header says of it.
#[derive(Clone, Copy)]
struct Flags {
    /// The flags that only tell frames apart: for the tag, for the file, and whether it is read-only.
    plain: u8,
    group: Option<u8>,
    compression: bool,
    encryption: Option<u8>,
    unsynchronisation: bool,
    data_length: Option<u32>,
}

impl Flags {
    fn new(flags: u16, version: u8) -> Flags {
        let optional = |bit: u16| if flags & bit != 0 { Some(0u8) } else { None };
        if version == 4 {
            Flags {
                plain: (flags >> 12 & 7) as u8,
                group: optional(0x0040),
                compression: flags & 0x0008 != 0,
                encryption: optional(0x0004),
                unsynchronisation: flags & 0x0002 != 0,
                data_length: if flags & 0x0001 != 0 { Some(0) } else { None },
            }
        } else {
            Flags {
                plain: (flags >> 13 & 7) as u8,
                group: optional(0x0020),
                compression: flags & 0x0080 != 0,
                encryption: optional(0x0040),
                unsynchronisation: false,
                data_length: None,
            }
        }
    }

    /// Bytes that differ for different flags.
    fn identity(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.push(self.plain);
        out.push(self.compression as u8);
        out.push(self.unsynchronisation as u8);
        for part in [self.group, self.encryption] {
            out.push(part.is_some() as u8);
            out.push(part.unwrap_or(0));
        }
        out.push(self.data_length.is_some() as u8);
        out.extend_from_slice(self.data_length.unwrap_or(0).to_be_bytes().as_slice());
        out
    }
}

enum Content {
    Picture(Picture),
    Text(String),
    /// A description and a text, or a link.
    UserText(String, String),
    UserLink(String, String),
    /// A comment or lyrics: the language, the description and the text.
    Comment([u8; 3], String, String),
    Link(String),
    /// Who did what: the roles, each with a name after it.
    People(Vec<String>),
    /// Whose identifier this is, and the identifier.
    Identifier(String, Vec<u8>),
    Time(u8, Timestamp),
    Other,
}

/// A frame, with what the order of the items depends on.
///
/// lofty replaces a frame that comes twice, and how it does that moves other frames. So all frames are kept here.
struct Frame {
    /// Its name in ID3v2.4, or three letters and a zero.
    id: [u8; 4],
    /// What two frames have to share to be the same to lofty, beside their pictures.
    identity: Vec<u8>,
    /// `None` for the kinds of frame that are never called empty.
    empty: Option<bool>,
    content: Content,
}

/// Joins parts so that different parts never give the same bytes.
fn joined(parts: &[&[u8]]) -> Vec<u8> {
    let mut all = Vec::new();
    for &part in parts {
        all.extend_from_slice((part.len() as u64).to_le_bytes().as_slice());
        all.extend_from_slice(part);
    }
    all
}

fn same_mime(a: &Option<MimeType>, b: &Option<MimeType>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => same(a.as_str().as_bytes(), b.as_str().as_bytes()),
        (None, None) => true,
        _ => false,
    }
}

fn same_text(a: &Option<String>, b: &Option<String>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => same(a.as_bytes(), b.as_bytes()),
        (None, None) => true,
        _ => false,
    }
}

impl Frame {
    fn of_time(id: [u8; 4], flags: &[u8], encoding: u8, time: Timestamp) -> Frame {
        let text = time_identity(time);
        let identity = joined(&[b"time", flags, &[encoding], text.as_slice()]);
        Frame { id, identity, empty: None, content: Content::Time(encoding, time) }
    }

    fn is(&self, name: &[u8]) -> bool {
        same(self.id.as_slice(), name)
    }

    fn is_same(&self, other: &Frame) -> bool {
        if !self.is(other.id.as_slice()) || !same(self.identity.as_slice(), other.identity.as_slice()) {
            return false;
        }
        match (&self.content, &other.content) {
            (Content::Picture(a), Content::Picture(b)) => {
                a.pic_type.as_u8() == b.pic_type.as_u8()
                    && same_mime(&a.mime_type, &b.mime_type)
                    && same_text(&a.description, &b.description)
                    && same(a.data.as_slice(), b.data.as_slice())
            }
            _ => true,
        }
    }
}

fn time_identity(time: Timestamp) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(time.year.to_be_bytes().as_slice());
    for part in [time.month, time.day, time.hour, time.minute, time.second] {
        out.push(part.is_some() as u8);
        out.push(part.unwrap_or(0));
    }
    out
}

/// The frames of one or more tags, in lofty's order.
pub struct Id3v2 {
    frames: Vec<Frame>,
}

fn is_one_per_tag(id: &[u8]) -> bool {
    const NAMES: [&str; 11] =
        ["MCDI", "ETCO", "MLLT", "SYTC", "RVRB", "PCNT", "RBUF", "POSS", "OWNE", "SEEK", "ASPI"];
    for name in NAMES {
        if same(name.as_bytes(), id) {
            return true;
        }
    }
    false
}

impl Id3v2 {
    fn new() -> Id3v2 {
        Id3v2 { frames: Vec::new() }
    }

    /// Adds a frame at the end, in place of an equal one.
    fn insert(&mut self, frame: Frame) {
        let replaced = self.replace(frame);
        // An empty frame does not replace one that is not.
        if let Some(replaced) = replaced {
            let mut is_empty = false;
            if let Some(last) = self.frames.last() {
                is_empty = last.empty.unwrap_or(false);
            }
            if is_empty && !replaced.empty.unwrap_or(true) {
                self.replace(replaced);
            }
        }
    }

    fn replace(&mut self, frame: Frame) -> Option<Frame> {
        let mut replaced = None;
        if is_one_per_tag(frame.id.as_slice()) {
            replaced = self.remove(frame.id);
        } else {
            let mut found = self.frames.len();
            for at in 0..self.frames.len() {
                if self.frames[at].is_same(&frame) {
                    found = at;
                    break;
                }
            }
            if found < self.frames.len() {
                replaced = Some(self.frames.remove(found));
            }
        }
        self.frames.push(frame);
        replaced
    }

    /// Removes the frames with this name and gives the first. The frames that were at the start change places with
    /// them, as they do in lofty.
    fn remove(&mut self, id: [u8; 4]) -> Option<Frame> {
        let mut found = 0usize;
        for at in 0..self.frames.len() {
            if at < self.frames.len() && self.frames[at].is(id.as_slice()) {
                if found < self.frames.len() {
                    self.frames.swap(found, at);
                }
                found = found.saturating_add(1);
            }
        }
        if found > self.frames.len() {
            return None;
        }
        let rest = self.frames.split_off(found);
        let removed = std::mem::replace(&mut self.frames, rest);
        for frame in removed {
            return Some(frame);
        }
        None
    }

    /// The first frame with this name, if it is text of four ASCII characters: two two-digit numbers.
    fn two_numbers(&self, id: &[u8]) -> Option<(u8, u8)> {
        for frame in &self.frames {
            if frame.is(id) {
                let Content::Text(text) = &frame.content else {
                    return None;
                };
                let text = text.as_bytes();
                if text.len() != 4 || !text.is_ascii() {
                    return None;
                }
                let first = parse_u32(part(text, 0, 2))?;
                let second = parse_u32(part(text, 2, 2))?;
                return Some((first as u8, second as u8));
            }
        }
        None
    }

    /// Makes one date of the year, date and time that ID3v2.3 has in separate frames.
    fn merge_dates(&mut self) {
        let Some(year) = self.remove(*b"TDRC") else {
            return;
        };
        let (encoding, old_time) = match &year.content {
            Content::Time(encoding, time) => (*encoding, *time),
            _ => {
                self.replace(year);
                return;
            }
        };
        if old_time.month.is_some() {
            return;
        }
        let mut time = Timestamp::of_year(old_time.year);
        let mut has_clock = false;
        let date = self.two_numbers(b"TDAT");
        if let Some((day, month)) = date {
            time.day = Some(day);
            time.month = Some(month);
            if let Some((hour, minute)) = self.two_numbers(b"TIME") {
                time.hour = Some(hour);
                time.minute = Some(minute);
                has_clock = true;
            }
        }
        let flags = Flags::new(0, 3).identity();
        self.replace(Frame::of_time(*b"TDRC", flags.as_slice(), encoding, time));
        if date.is_some() {
            self.remove(*b"TDAT");
        }
        if has_clock {
            self.remove(*b"TIME");
        }
    }

    /// Adds the frames of a tag found later in the file.
    pub fn append(&mut self, later: Id3v2) {
        for frame in later.frames {
            self.replace(frame);
        }
    }

    pub fn into_tag(self) -> Tag {
        let mut tag = Tag::new(TagType::Id3v2);
        for frame in self.frames {
            add_frame(&mut tag, frame);
        }
        tag
    }
}

/// Adds the texts that nulls part.
fn add_texts(tag: &mut Tag, key: ItemKey, text: String) {
    if find_byte(text.as_bytes(), 0).is_none() {
        tag.push_text(key, text);
        return;
    }
    for text in pieces(text.as_bytes(), 0) {
        tag.push_text(key, text);
    }
}

/// A number as it stands in the text, without the white space around it.
fn number_in(text: &[u8]) -> Option<String> {
    let text = match std::str::from_utf8(text) {
        Ok(text) => text.trim(),
        Err(_) => return None,
    };
    parse_u32(text.as_bytes())?;
    Some(String::from(text))
}

/// Adds a number that may have the total after it. False means that it is not one.
fn add_pair(tag: &mut Tag, text: &[u8], number_key: ItemKey, total_key: ItemKey) -> bool {
    let mut end = text.len();
    for at in 0..text.len() {
        if text[at] == 0 || text[at] == b'/' {
            end = at;
            break;
        }
    }
    let Some(number) = number_in(part(text, 0, end)) else {
        return false;
    };
    if end < text.len() {
        let Some(total) = number_in(rest(text, end + 1)) else {
            return false;
        };
        tag.push_text(number_key, number);
        tag.push_text(total_key, total);
    } else {
        tag.push_text(number_key, number);
    }
    true
}

/// A genre by its number or its name.
fn genre_name(text: &[u8]) -> String {
    if text.len() <= 3 {
        if let Some(number) = parse_u32(text)
            && let Some(name) = genre(number as usize)
        {
            return String::from(name);
        }
        if same(text, b"RX") {
            return String::from("Remix");
        }
        if same(text, b"CR") {
            return String::from("Cover");
        }
    }
    text_of(text)
}

fn find_byte(text: &[u8], wanted: u8) -> Option<usize> {
    for at in 0..text.len() {
        if text[at] == wanted {
            return Some(at);
        }
    }
    None
}

/// Adds genres, which nulls part, or brackets as in `(4)(17)Rock`.
fn add_genres(tag: &mut Tag, text: &[u8]) {
    let mut left = text;
    for _ in 0..text.len() {
        if left.is_empty() {
            break;
        }
        let name;
        if let Some(end) = find_byte(left, 0) {
            name = genre_name(part(left, 0, end));
            left = rest(left, end.saturating_add(1));
        } else if let (b'(', Some(end)) = (byte(left, 0), find_byte(left, b')')) {
            // "((" quotes a bracket, so the one that closes it belongs to the name.
            let count = if byte(left, 1) == b'(' { end } else { end.saturating_sub(1) };
            name = genre_name(part(left, 1, count));
            left = rest(left, end.saturating_add(1));
        } else {
            name = genre_name(left);
            left = &[];
        }
        tag.push_text(ItemKey::Genre, name);
    }
}

fn add_people(tag: &mut Tag, people: Vec<String>) {
    let mut role = None;
    for text in people {
        let Some(key) = role else {
            let name = text.as_bytes();
            role = Some(if same(name, b"producer") {
                Some(ItemKey::Producer)
            } else if same(name, b"arranger") {
                Some(ItemKey::Arranger)
            } else if same(name, b"engineer") {
                Some(ItemKey::Engineer)
            } else if same(name, b"DJ-mix") {
                Some(ItemKey::MixDj)
            } else if same(name, b"mix") {
                Some(ItemKey::MixEngineer)
            } else {
                None
            });
            continue;
        };
        if let Some(key) = key {
            tag.push_text(key, text);
        }
        role = None;
    }
}

fn add_comment(tag: &mut Tag, key: ItemKey, lang: [u8; 3], description: String, text: &str) {
    let mut description = description;
    for text in pieces(text.as_bytes(), 0) {
        // Only the first has it, as in lofty.
        let description = std::mem::take(&mut description);
        tag.push_item(TagItem { key, value: ItemValue::Text(text), lang, description });
    }
}

/// Adds the items of a frame to the tag.
fn add_frame(tag: &mut Tag, frame: Frame) {
    let id = frame.id;
    let id = id.as_slice();
    let name = match std::str::from_utf8(id) {
        Ok(name) => name,
        Err(_) => "",
    };
    let key = ItemKey::from_key(TagType::Id3v2, name);
    match frame.content {
        Content::Picture(picture) => tag.push_picture(picture),
        Content::Text(text) => {
            let bytes = text.as_bytes();
            if same(id, b"TCON") {
                add_genres(tag, bytes);
            } else if same(id, b"TRCK") && add_pair(tag, bytes, ItemKey::TrackNumber, ItemKey::TrackTotal)
                || same(id, b"TPOS") && add_pair(tag, bytes, ItemKey::DiscNumber, ItemKey::DiscTotal)
                || same(id, b"MVIN") && add_pair(tag, bytes, ItemKey::MovementNumber, ItemKey::MovementTotal)
            {
            } else if let Some(key) = key {
                add_texts(tag, key, text);
            }
        }
        Content::UserText(description, text) => {
            if !description.is_empty()
                && let Some(key) = ItemKey::from_key(TagType::Id3v2, description.as_str())
            {
                add_texts(tag, key, text);
            }
        }
        Content::UserLink(description, text) => {
            if !description.is_empty()
                && description.len() != 4
                && let Some(key) = ItemKey::from_key(TagType::Id3v2, description.as_str())
            {
                for text in pieces(text.as_bytes(), 0) {
                    tag.push_locator(key, text);
                }
            }
        }
        Content::Comment(lang, description, text) => {
            let key = if same(id, b"COMM") { ItemKey::Comment } else { ItemKey::UnsyncLyrics };
            add_comment(tag, key, lang, description, text.as_str());
        }
        Content::Link(link) => {
            if let Some(key) = key {
                tag.push_locator(key, link);
            }
        }
        Content::People(people) => {
            if same(id, b"TIPL") {
                add_people(tag, people);
            }
        }
        Content::Identifier(owner, identifier) => {
            if same(owner.as_bytes(), b"http://musicbrainz.org") {
                tag.push_text(ItemKey::MusicBrainzRecordingId, latin1_decode(identifier.as_slice()));
            }
        }
        Content::Time(_, time) => {
            if let Some(key) = key
                && time.is_valid()
            {
                tag.push_text(key, time.to_text());
            }
        }
        Content::Other => {}
    }
}

/// What frames of ID3v2.2 are called in ID3v2.4.
const UPGRADES: [(&str, &str); 71] = [
    ("BUF", "RBUF"), ("CNT", "PCNT"), ("COM", "COMM"), ("CRA", "AENC"), ("ETC", "ETCO"),
    ("GEO", "GEOB"), ("IPL", "TIPL"), ("MCI", "MCDI"), ("MLL", "MLLT"), ("PIC", "APIC"),
    ("POP", "POPM"), ("REV", "RVRB"), ("SLT", "SYLT"), ("STC", "SYTC"), ("TAL", "TALB"),
    ("TBP", "TBPM"), ("TCM", "TCOM"), ("TCO", "TCON"), ("TCP", "TCMP"), ("TCR", "TCOP"),
    ("TDY", "TDLY"), ("TEN", "TENC"), ("TFT", "TFLT"), ("TKE", "TKEY"), ("TLA", "TLAN"),
    ("TLE", "TLEN"), ("TMT", "TMED"), ("TOA", "TOPE"), ("TOF", "TOFN"), ("TOL", "TOLY"),
    ("TOR", "TDOR"), ("TOT", "TOAL"), ("TP1", "TPE1"), ("TP2", "TPE2"), ("TP3", "TPE3"),
    ("TP4", "TPE4"), ("TPA", "TPOS"), ("TPB", "TPUB"), ("TRC", "TSRC"), ("TRD", "TDRC"),
    ("TRK", "TRCK"), ("TS2", "TSO2"), ("TSA", "TSOA"), ("TSC", "TSOC"), ("TSP", "TSOP"),
    ("TSS", "TSSE"), ("TST", "TSOT"), ("TT1", "TIT1"), ("TT2", "TIT2"), ("TT3", "TIT3"),
    ("TXT", "TEXT"), ("TXX", "TXXX"), ("TYE", "TDRC"), ("UFI", "UFID"), ("ULT", "USLT"),
    ("WAF", "WOAF"), ("WAR", "WOAR"), ("WAS", "WOAS"), ("WCM", "WCOM"), ("WCP", "WCOP"),
    ("WPB", "WPUB"), ("WXX", "WXXX"), ("PCS", "PCST"), ("TCT", "TCAT"), ("TDS", "TDES"),
    ("TID", "TGID"), ("WFD", "WFED"), ("MVI", "MVIN"), ("MVN", "MVNM"), ("GP1", "GRP1"),
    ("TDR", "TDRL"),
];

/// Four letters, or three and a zero.
fn four(name: &[u8]) -> [u8; 4] {
    [byte(name, 0), byte(name, 1), byte(name, 2), byte(name, 3)]
}

/// The ID3v2.4 name of a frame, or `None` if no frame can be called this.
fn frame_id(bytes: &[u8], version: u8) -> Option<[u8; 4]> {
    let text = if version == 2 { bytes } else { without_end_nulls(bytes) };
    if text.len() != 3 && text.len() != 4 {
        return None;
    }
    for &byte in text {
        if !(byte >= b'A' && byte <= b'Z' || byte >= b'0' && byte <= b'9') {
            return None;
        }
    }
    if bytes.len() == 3 {
        for (short, name) in &UPGRADES {
            if same(short.as_bytes(), text) {
                return Some(four(name.as_bytes()));
            }
        }
    } else if version == 3 {
        if same(text, b"TORY") {
            return Some(*b"TDOR");
        }
        if same(text, b"TYER") {
            return Some(*b"TDRC");
        }
        if same(text, b"IPLS") {
            return Some(*b"TIPL");
        }
    }
    Some(four(text))
}

/// What a frame has after its header, as it is read from the front.
struct Body<'a> {
    left: &'a [u8],
    /// Whether an error comes after this, and not the end.
    broken: bool,
}

impl<'a> Body<'a> {
    fn u8(&mut self) -> Option<u8> {
        let left = self.left;
        if left.is_empty() {
            return None;
        }
        self.left = rest(left, 1);
        Some(left[0])
    }

    fn take(&mut self, count: usize) -> Result<&'a [u8]> {
        let left = self.left;
        if count > left.len() {
            self.left = &[];
            return invalid("failed to fill whole buffer");
        }
        self.left = rest(left, count);
        Ok(part(left, 0, count))
    }

    fn all(&mut self) -> Result<&'a [u8]> {
        let left = self.left;
        self.left = &[];
        if self.broken { invalid("corrupt deflate stream") } else { Ok(left) }
    }

    /// What comes before the next null, which has two bytes in UTF-16, and how many bytes that took.
    fn to_null(&mut self, encoding: Encoding) -> (&'a [u8], usize) {
        let left = self.left;
        let is_wide = match encoding {
            Encoding::Utf16 | Encoding::Utf16Be => true,
            _ => false,
        };
        if is_wide {
            for at in 0..left.len() / 2 {
                if byte(left, at * 2) == 0 && byte(left, at * 2 + 1) == 0 {
                    self.left = rest(left, at * 2 + 2);
                    return (part(left, 0, at * 2), at * 2 + 2);
                }
            }
            self.left = &[];
            let even = left.len() / 2 * 2;
            return (part(left, 0, even), even);
        }
        for at in 0..left.len() {
            if left[at] == 0 {
                self.left = rest(left, at + 1);
                return (part(left, 0, at), at + 1);
            }
        }
        self.left = &[];
        (left, left.len())
    }

    fn text_to_null(&mut self, encoding: Encoding) -> Result<Decoded> {
        let (text, _) = self.to_null(encoding);
        decode(text, encoding, [0, 0])
    }

    fn all_text(&mut self, encoding: Encoding) -> Result<String> {
        Ok(decode(self.all()?, encoding, [0, 0])?.content)
    }
}

#[derive(Clone, Copy)]
struct RawFrame {
    id: [u8; 4],
    flags: Flags,
    version: u8,
}

/// What became of a frame's content.
enum Parsed {
    Frame(Frame),
    /// lofty sees no frame.
    Nothing,
    /// A chapter or a table of contents: frames are to follow.
    Nested(Frame),
}

impl RawFrame {
    fn is(&self, name: &[u8]) -> bool {
        same(self.id.as_slice(), name)
    }

    /// A frame that is the same as another if these parts are.
    fn with(&self, empty: Option<bool>, content: Content, parts: &[&[u8]]) -> Result<Parsed> {
        Ok(Parsed::Frame(Frame { id: self.id, identity: joined(parts), empty, content }))
    }

    fn binary(&self, data: &[u8]) -> Result<Parsed> {
        let flags = self.flags.identity();
        self.with(Some(data.is_empty()), Content::Other, &[b"binary", flags.as_slice(), data])
    }

    fn encoding(&self, byte: u8) -> Result<Encoding> {
        if self.version == 2 && byte > 1 {
            return invalid("ID3v2.2 only supports Latin-1 and UTF-16 encodings");
        }
        Encoding::from_u8(byte)
    }

    fn picture(&self, body: &mut Body<'_>) -> Result<Parsed> {
        let encoding = Encoding::from_u8(byte(body.take(1)?, 0))?;
        let mime_type = if self.version == 2 {
            let format = body.take(3)?;
            if same(format, b"PNG") {
                Some(MimeType::Png)
            } else if same(format, b"JPG") {
                Some(MimeType::Jpeg)
            } else {
                return invalid("unexpected picture format");
            }
        } else {
            let text = body.text_to_null(Encoding::Latin1)?.content;
            if text.is_empty() { None } else { Some(MimeType::from_str(text.as_str())) }
        };
        let pic_type = PictureType::from_u8(byte(body.take(1)?, 0));
        let text = body.text_to_null(encoding)?.content;
        let description = if text.is_empty() { None } else { Some(text) };
        let data = body.all()?.to_vec();
        let flags = self.flags.identity();
        let empty = Some(data.is_empty());
        let picture = Picture { pic_type, mime_type, description, data };
        let parts: [&[u8]; 2] = [flags.as_slice(), &[encoding.number()]];
        self.with(empty, Content::Picture(picture), &parts)
    }

    fn user_text(&self, body: &mut Body<'_>) -> Result<Parsed> {
        let Some(encoding) = body.u8() else {
            return Ok(Parsed::Nothing);
        };
        let encoding = self.encoding(encoding)?;
        let description = body.text_to_null(encoding)?;
        let text = if encoding.is_utf16() {
            let text = body.all()?;
            let is_marked = starts_with(text, b"\xff\xfe") || starts_with(text, b"\xfe\xff");
            let bom = if is_marked { [byte(text, 0), byte(text, 1)] } else { description.bom };
            if !text.is_empty() && bom[0] == 0 && bom[1] == 0 {
                return invalid("UTF-16 string has no byte order mark");
            }
            utf16_decode(text, bom[0] == 0xfe)?
        } else {
            body.all_text(encoding)?
        };
        let description = description.content;
        let identity = joined(&[b"text", description.as_bytes()]);
        let empty = Some(text.is_empty());
        Ok(Parsed::Frame(Frame { id: self.id, identity, empty, content: Content::UserText(description, text) }))
    }

    fn user_link(&self, body: &mut Body<'_>) -> Result<Parsed> {
        let Some(encoding) = body.u8() else {
            return Ok(Parsed::Nothing);
        };
        let encoding = self.encoding(encoding)?;
        let description = body.text_to_null(encoding)?.content;
        let link = body.all_text(Encoding::Latin1)?;
        let identity = joined(&[b"link", description.as_bytes()]);
        let empty = Some(link.is_empty());
        Ok(Parsed::Frame(Frame { id: self.id, identity, empty, content: Content::UserLink(description, link) }))
    }

    fn comment(&self, body: &mut Body<'_>) -> Result<Parsed> {
        let Some(encoding) = body.u8() else {
            return Ok(Parsed::Nothing);
        };
        let encoding = self.encoding(encoding)?;
        let lang = body.take(3)?;
        let lang = [byte(lang, 0), byte(lang, 1), byte(lang, 2)];
        let description = body.text_to_null(encoding)?;
        let text = if encoding.is_utf16() && description.bom[0] != 0 {
            let (text, _) = body.to_null(encoding);
            utf16_decode_marked(text, description.bom[0] == 0xfe)?
        } else {
            body.all_text(encoding)?
        };
        let description = description.content;
        let identity = joined(&[b"text", lang.as_slice(), description.as_bytes()]);
        let empty = Some(text.is_empty());
        let content = Content::Comment(lang, description, text);
        Ok(Parsed::Frame(Frame { id: self.id, identity, empty, content }))
    }

    fn people(&self, body: &mut Body<'_>) -> Result<Parsed> {
        let encoding = self.encoding(byte(body.take(1)?, 0))?;
        let (role, used) = body.to_null(encoding);
        let role = decode(role, encoding, [0, 0])?;
        if used == 0 {
            return Ok(Parsed::Nothing);
        }
        let bom = if encoding.is_utf16() { role.bom } else { [0, 0] };
        let mut texts = Vec::new();
        texts.push(role.content);
        let (name, _) = body.to_null(encoding);
        texts.push(decode(name, encoding, bom)?.content);
        for _ in 0..body.left.len() {
            let (role, role_used) = body.to_null(encoding);
            let role = decode(role, encoding, bom)?.content;
            let (name, name_used) = body.to_null(encoding);
            let name = decode(name, encoding, bom)?.content;
            if role_used == 0 || name_used == 0 {
                break;
            }
            texts.push(role);
            texts.push(name);
        }
        let mut identity = joined(&[b"people", self.flags.identity().as_slice(), &[encoding.number()]]);
        for text in &texts {
            identity.append(&mut joined(&[text.as_bytes()]));
        }
        Ok(Parsed::Frame(Frame { id: self.id, identity, empty: Some(false), content: Content::People(texts) }))
    }

    /// The frames that hold no item, but can be wrong.
    fn other(&self, body: &mut Body<'_>) -> Result<Parsed> {
        let latin1 = Encoding::Latin1;
        if self.is(b"RVA2") {
            let name = body.text_to_null(latin1)?.content;
            for _ in 0..body.left.len() {
                if body.u8().is_none() {
                    break;
                }
                let peak_bits = byte(body.take(3)?, 2) as usize;
                body.take((peak_bits + 7) / 8)?;
            }
            return self.with(None, Content::Other, &[b"name", name.as_bytes()]);
        }
        if self.is(b"OWNE") {
            let Some(encoding) = body.u8() else {
                return Ok(Parsed::Nothing);
            };
            let encoding = Encoding::from_u8(encoding)?;
            body.text_to_null(latin1)?;
            utf8_decode(body.take(8)?)?;
            body.all_text(encoding)?;
            return self.with(None, Content::Other, &[]);
        }
        if self.is(b"ETCO") {
            let Some(format) = body.u8() else {
                return Ok(Parsed::Nothing);
            };
            if format != 1 && format != 2 {
                return invalid("bad timestamp format");
            }
            let mut empty = true;
            for _ in 0..body.left.len() {
                if body.u8().is_none() {
                    break;
                }
                body.take(4)?;
                empty = false;
            }
            return self.with(Some(empty), Content::Other, &[]);
        }
        if self.is(b"PRIV") {
            let owner = body.text_to_null(latin1)?.content;
            let data = body.all()?;
            let flags = self.flags.identity();
            let parts: [&[u8]; 4] = [b"private", flags.as_slice(), owner.as_bytes(), data];
            return self.with(Some(data.is_empty()), Content::Other, &parts);
        }
        if self.is(b"POPM") {
            let email = body.text_to_null(latin1)?.content;
            body.take(1)?;
            body.all()?;
            return self.with(None, Content::Other, &[b"email", email.as_bytes()]);
        }
        let data = body.all()?;
        self.binary(data)
    }

    /// The start of a chapter or a table of contents.
    fn nested(&self, body: &mut Body<'_>) -> Result<Parsed> {
        if self.version == 2 {
            return invalid("frame is not in ID3v2.2");
        }
        let name = body.text_to_null(Encoding::Latin1)?.content;
        if self.is(b"CHAP") {
            body.take(16)?;
        } else {
            let count = byte(body.take(2)?, 1);
            for _ in 0..count {
                body.text_to_null(Encoding::Latin1)?;
            }
        }
        let identity = joined(&[b"name", name.as_bytes()]);
        Ok(Parsed::Nested(Frame { id: self.id, identity, empty: None, content: Content::Other }))
    }

    fn time(&self, body: &mut Body<'_>) -> Result<Parsed> {
        let encoding = Encoding::from_u8(byte(body.take(1)?, 0))?;
        let text = body.all_text(encoding)?;
        match Timestamp::parse(text.as_bytes())? {
            Some(time) => {
                let flags = self.flags.identity();
                Ok(Parsed::Frame(Frame::of_time(self.id, flags.as_slice(), encoding.number(), time)))
            }
            None => Ok(Parsed::Nothing),
        }
    }

    /// Reads a frame that is not encrypted. What it has after its last field stays in the body.
    fn parse(&self, body: &mut Body<'_>) -> Result<Parsed> {
        let first = self.id[0];
        if self.is(b"APIC") {
            self.picture(body)
        } else if self.is(b"TXXX") {
            self.user_text(body)
        } else if self.is(b"WXXX") {
            self.user_link(body)
        } else if self.is(b"COMM") || self.is(b"USLT") {
            self.comment(body)
        } else if self.is(b"TIPL") || self.is(b"TMCL") {
            self.people(body)
        } else if self.is(b"UFID") {
            let owner = body.text_to_null(Encoding::Latin1)?.content;
            let identifier = body.all()?.to_vec();
            let identity = joined(&[b"owner", owner.as_bytes()]);
            let empty = Some(identifier.is_empty());
            Ok(Parsed::Frame(Frame { id: self.id, identity, empty, content: Content::Identifier(owner, identifier) }))
        } else if self.is(b"CHAP") || self.is(b"CTOC") {
            self.nested(body)
        } else if self.is(b"TDEN") || self.is(b"TDOR") || self.is(b"TDRC") || self.is(b"TDRL") || self.is(b"TDTG") {
            self.time(body)
        } else if first == b'T' || self.is(b"GRP1") || self.is(b"MVNM") || self.is(b"MVIN") {
            let Some(encoding) = body.u8() else {
                return Ok(Parsed::Nothing);
            };
            let text = body.all_text(self.encoding(encoding)?)?;
            self.with(Some(text.is_empty()), Content::Text(text), &[])
        } else if first == b'W' {
            let (link, used) = body.to_null(Encoding::Latin1);
            if used == 0 {
                return Ok(Parsed::Nothing);
            }
            let link = latin1_decode(link);
            self.with(Some(link.is_empty()), Content::Link(link), &[])
        } else {
            self.other(body)
        }
    }
}

/// How a frame's content lies in the data around it.
#[derive(Clone, Copy)]
enum Packing {
    Plain,
    Unsynchronised,
    Compressed,
}

/// How much of `raw` lofty has read once it has read `count` bytes of what that holds.
fn raw_len(raw: &[u8], packing: Packing, count: usize) -> usize {
    match packing {
        Packing::Plain => count.min(raw.len()),
        Packing::Compressed => raw.len(),
        Packing::Unsynchronised => {
            let mut seen = 0usize;
            let mut after_ff = false;
            let mut used = 0usize;
            for at in 0..raw.len() {
                if seen >= count {
                    break;
                }
                used = at + 1;
                if after_ff && raw[at] == 0 {
                    after_ff = false;
                    continue;
                }
                seen += 1;
                after_ff = raw[at] == 0xff;
            }
            (used / CHUNK).saturating_add(if used % CHUNK == 0 { 0 } else { 1 }).saturating_mul(CHUNK).min(raw.len())
        }
    }
}

/// The header of a frame, and where its content starts.
struct Start {
    frame: RawFrame,
    at: usize,
    size: usize,
}

enum Next {
    /// No more frames; this much was read to see that.
    End(usize),
    /// Nothing of use in so many bytes.
    Skip(usize),
    Frame(Start),
}

fn read_start(data: &[u8], version: u8, unsynchronisation: bool) -> Result<Next> {
    let header_len = if version == 2 { 6 } else { 10 };
    if data.len() < header_len || byte(data, 0) == 0 {
        return Ok(Next::End(header_len.min(data.len())));
    }
    let mut size = if version == 2 {
        (byte(data, 3) as u32) << 16 | (byte(data, 4) as u32) << 8 | byte(data, 5) as u32
    } else {
        u32_be(data, 4).unwrap_or(0)
    };
    if version == 4 {
        size = unsynch(size);
    }
    // Some programs put ID3v2.2 names in ID3v2.3 tags.
    let is_short = version == 2 || version == 3 && byte(data, 3) == 0;
    let Some(id) = frame_id(part(data, 0, if is_short { 3 } else { 4 }), version) else {
        return Ok(Next::Skip(header_len + size as usize));
    };
    let mut flags = Flags::new(0, 3);
    if version != 2 {
        flags = Flags::new((byte(data, 8) as u16) << 8 | byte(data, 9) as u16, version);
    }
    if unsynchronisation && version == 4 {
        flags.unsynchronisation = true;
    }
    if size == 0 {
        return Ok(Next::Skip(header_len));
    }
    let mut at = header_len;
    let mut extra = 0;
    if flags.encryption.is_some() {
        flags.encryption = Some(byte(data, at));
        at += 1;
        extra += 1;
    }
    if flags.group.is_some() {
        flags.group = Some(byte(data, at));
        at += 1;
        extra += 1;
    }
    if flags.data_length.is_some() || flags.compression {
        flags.data_length = Some(unsynch(u32_be(data, at).unwrap_or(0)));
        at += 4;
        extra += 4;
    }
    if at > data.len() {
        return invalid("failed to fill whole buffer");
    }
    if size <= extra {
        return invalid("ID3v2 frame is too small");
    }
    Ok(Next::Frame(Start { frame: RawFrame { id, flags, version }, at, size: (size - extra) as usize }))
}

/// A tag, or a chapter in it, whose frames are being read.
struct Level {
    data: Vec<u8>,
    /// Whether an error comes after this data, and not the end.
    broken: bool,
    /// Where the next frame starts.
    at: usize,
    /// Where the content of this frame starts, how long it is, how it is packed, and how much of it came before the
    /// frames in it.
    start: usize,
    size: usize,
    packing: Packing,
    before: usize,
    /// The chapter that this is.
    chapter: Option<Frame>,
}

/// Reads frames until there are none, and puts those that are not in a chapter in the tag.
fn read_frames<S: Source>(
    source: &mut S,
    data: Vec<u8>,
    version: u8,
    unsynchronisation: bool,
    tag: &mut Id3v2,
) -> Result<()> {
    let mut outer: Vec<Level> = Vec::new();
    let mut level = Level { data, broken: false, at: 0, start: 0, size: 0, packing: Packing::Plain, before: 0, chapter: None };
    for _ in 0..MAX_FRAMES {
        let is_inner = !outer.is_empty();
        let left = rest(level.data.as_slice(), level.at);
        let next = read_start(left, version, unsynchronisation && !is_inner)?;
        let start = match next {
            Next::End(used) => {
                let used = level.at.saturating_add(used);
                let Some(parent) = outer.pop() else {
                    return Ok(());
                };
                if outer.is_empty()
                    && let Some(chapter) = level.chapter.take()
                {
                    tag.insert(chapter);
                }
                level = parent;
                let raw = part(level.data.as_slice(), level.start, level.size);
                let used = raw_len(raw, level.packing, level.before.saturating_add(used));
                level.at = level.start.saturating_add(used);
                continue;
            }
            Next::Skip(used) => {
                if level.broken && used > left.len() {
                    return invalid("corrupt deflate stream");
                }
                level.at = level.at.saturating_add(used);
                continue;
            }
            Next::Frame(start) => start,
        };
        let mut raw = part(left, start.at, start.size);
        let flags = start.frame.flags;
        let mut unpacked = Vec::new();
        let mut packing = Packing::Plain;
        let mut broken = level.broken && raw.len() < start.size;
        if broken && (flags.unsynchronisation || flags.compression) {
            // The chunk that the error is in is lost whole.
            let chunk = if flags.unsynchronisation { CHUNK } else { PACKED_CHUNK };
            raw = part(raw, 0, raw.len() / chunk * chunk);
        }
        if flags.unsynchronisation {
            unpacked = synchronised(raw);
            packing = Packing::Unsynchronised;
        }
        if flags.compression {
            let packed = if flags.unsynchronisation { unpacked.as_slice() } else { raw };
            let (inflated, is_whole) = source.inflate(packed);
            unpacked = inflated;
            broken = !is_whole;
            packing = Packing::Compressed;
        }
        let content = match packing {
            Packing::Plain => raw,
            _ => unpacked.as_slice(),
        };
        let mut body = Body { left: content, broken };
        let parsed = if flags.encryption.is_some() {
            if flags.data_length.is_none() {
                return invalid("encrypted ID3v2 frame has no data length indicator");
            }
            let data = body.take(start.size)?;
            start.frame.binary(data)?
        } else {
            start.frame.parse(&mut body)?
        };
        let mut before = content.len().saturating_sub(body.left.len());
        let content_start = level.at.saturating_add(start.at);
        match parsed {
            Parsed::Frame(frame) => {
                if !is_inner {
                    tag.insert(frame);
                }
            }
            Parsed::Nothing => {
                // lofty skips the rest of an empty frame.
                if broken && body.left.len() < start.size {
                    return invalid("corrupt deflate stream");
                }
                before = before.saturating_add(start.size);
            }
            Parsed::Nested(chapter) => {
                if outer.len() >= MAX_DEPTH {
                    return invalid("ID3v2 chapters lie too deep in each other");
                }
                let inner = body.left.to_vec();
                level.start = content_start;
                level.size = start.size;
                level.packing = packing;
                level.before = before;
                let inner = Level { data: inner, broken, at: 0, start: 0, size: 0, packing: Packing::Plain, before: 0, chapter: Some(chapter) };
                outer.push(std::mem::replace(&mut level, inner));
                continue;
            }
        }
        level.at = content_start.saturating_add(raw_len(raw, packing, before));
    }
    invalid("ID3v2 tag has too many frames")
}

/// Reads the tag whose content, and perhaps more, this is.
fn parse<S: Source>(source: &mut S, header: Header, data: Vec<u8>) -> Result<Id3v2> {
    let mut data = data;
    data.truncate(header.size.saturating_sub(header.extended_size) as usize);
    let mut tag = Id3v2::new();
    if header.unsynchronisation && header.version < 4 {
        data = synchronised(data.as_slice());
    }
    let is_each = header.unsynchronisation && header.version == 4;
    read_frames(source, data, header.version, is_each, &mut tag)?;
    if header.version == 3 {
        tag.merge_dates();
    }
    Ok(tag)
}

/// Reads the tag that is here, up to its footer. It may end where the file does.
pub fn read_tag<S: Source>(input: &mut Input<S>) -> Result<(Header, Id3v2)> {
    let header = Header::read(input)?;
    let data = read_available(input, header.size.saturating_sub(header.extended_size) as u64);
    let tag = parse(input.source(), header, data)?;
    Ok((header, tag))
}

/// Reads a tag that fills a chunk.
pub fn read_from<S: Source>(content: &[u8], source: &mut S) -> Result<Id3v2> {
    let len = content.len() as u64;
    let mut input = Input::new(Memory { data: content }, len);
    let header = Header::read(&mut input)?;
    let data = read_available(&mut input, header.size.saturating_sub(header.extended_size) as u64);
    parse(source, header, data)
}

/// Reads the tag whose header was just read, and steps over its footer. All of it has to be there.
fn read_whole<S: Source>(input: &mut Input<S>, header: Header) -> Result<Id3v2> {
    let data = read_vec(input, header.size as usize)?;
    if header.footer {
        input.skip(10);
    }
    parse(input.source(), header, data)
}

/// Reads the tag that is here, if there is one.
pub fn find_id3v2<S: Source>(input: &mut Input<S>) -> Result<Option<(Header, Id3v2)>> {
    let start = input.position();
    let Ok(header) = Header::read(input) else {
        input.seek(start);
        return Ok(None);
    };
    Ok(Some((header, read_whole(input, header)?)))
}

/// Steps over the tag that is here, if there is one, without looking into it.
pub fn skip<S: Source>(input: &mut Input<S>) -> Result<()> {
    let start = input.position();
    let Ok(header) = Header::read(input) else {
        input.seek(start);
        return Ok(());
    };
    read_vec(input, header.size as usize)?;
    input.skip(if header.footer { 10 } else { 0 });
    Ok(())
}

/// Reads the tag that is here, if there is one.
pub fn read_first<S: Source>(input: &mut Input<S>) -> Result<Option<Tag>> {
    match find_id3v2(input)? {
        Some((_, tag)) => Ok(Some(tag.into_tag())),
        None => Ok(None),
    }
}

/// Reads the header of a tag that starts within the next `window` bytes.
pub fn find_header_in_junk<S: Source>(input: &mut Input<S>, window: u64) -> Result<Option<Header>> {
    let start = input.position();
    let junk = read_available(input, window);
    for at in 0..junk.len() {
        if starts_with(rest(junk.as_slice(), at), b"ID3") {
            input.seek(start.saturating_add(at as u64));
            if let Ok(header) = Header::read(input) {
                return Ok(Some(header));
            }
            break;
        }
    }
    input.seek(start);
    Ok(None)
}

/// Reads a tag that starts within the next `window` bytes.
pub fn find_in_junk<S: Source>(input: &mut Input<S>, window: u64) -> Result<Option<Id3v2>> {
    match find_header_in_junk(input, window)? {
        Some(header) => Ok(Some(read_whole(input, header)?)),
        None => Ok(None),
    }
}

/// A field of ID3v1, which a null may end.
fn field(data: &[u8], at: usize, count: usize) -> Option<String> {
    let field = part(data, at, count);
    let end = find_byte(field, 0).unwrap_or(field.len());
    if end == 0 && !field.is_empty() { None } else { Some(latin1_decode(part(field, 0, end))) }
}

/// Reads the ID3v1 tag at the end of the file, and leaves the input before it, or at the end if there is none.
pub fn find_id3v1<S: Source>(input: &mut Input<S>) -> Result<Option<Tag>> {
    let len = input.len();
    input.seek(len);
    if len < 128 {
        return Ok(None);
    }
    input.back(128);
    let start = input.position();
    let data = read_vec(input, 128)?;
    let data = data.as_slice();
    if !starts_with(data, b"TAG") {
        input.seek(len);
        return Ok(None);
    }
    input.seek(start);
    let mut tag = Tag::new(TagType::Id3v1);
    if let Some(text) = field(data, 3, 30) {
        tag.push_text(ItemKey::TrackTitle, text);
    }
    if let Some(text) = field(data, 33, 30) {
        tag.push_text(ItemKey::TrackArtist, text);
    }
    if let Some(text) = field(data, 63, 30) {
        tag.push_text(ItemKey::AlbumTitle, text);
    }
    let year = part(data, 93, 4);
    if byte(year, 0) != b'+'
        && let Some(year) = parse_u32(year)
    {
        tag.push_text(ItemKey::Year, decimal(year));
    }
    // ID3v1.1 has the track number in the last byte of the comment, after a null.
    let track = byte(data, 126);
    let has_track = byte(data, 125) == 0 && track != 0;
    if let Some(text) = field(data, 97, if has_track { 29 } else { 30 }) {
        tag.push_text(ItemKey::Comment, text);
    }
    if has_track {
        tag.push_text(ItemKey::TrackNumber, decimal(track as u32));
    }
    if let Some(name) = genre(byte(data, 127) as usize) {
        tag.push_text(ItemKey::Genre, String::from(name));
    }
    Ok(Some(tag))
}

/// Where lofty looks for a Lyrics3v2 tag. It compares eight bytes with nine there and so never finds one, but it
/// refuses a file that is too short to look.
pub fn check_lyrics3v2<S: Source>(input: &mut Input<S>) -> Result<()> {
    if input.position() < 15 { invalid("file is too short") } else { Ok(()) }
}
