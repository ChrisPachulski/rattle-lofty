//! ID3v2 tags, and the ID3v1 and Lyrics3 tags at the end of a file.
//!
//! Every frame is parsed far enough to refuse what lofty refuses, because one bad frame makes it give
//! up on the file. Only the pictures are kept.

use std::io::{self, Read, Seek, SeekFrom};

use rattle_flate2::read::ZlibDecoder;

use crate::error::{Result, invalid};
use crate::picture::{MimeType, Picture, PictureType};
use crate::tag::{Tag, TagType};
use crate::text::{
    TextEncoding, decode_rest, decode_terminated, utf8_decode_str, utf16_decode,
    utf16_decode_terminated,
};
use crate::timestamp::Timestamp;
use crate::util::{discard, position, read_u8, read_u16_be, read_u32_be, read_vec, unsynch};

/// The version of a tag: 2, 3 or 4.
type Version = u8;

#[derive(Debug, Clone, Copy)]
pub(crate) struct Header {
    version: Version,
    unsynchronisation: bool,
    pub(crate) footer: bool,
    /// Without this header.
    pub(crate) size: u32,
    extended_size: u32,
}

impl Header {
    pub(crate) fn parse<R: Read>(reader: &mut R) -> Result<Header> {
        let mut header = [0u8; 10];
        reader.read_exact(&mut header)?;
        if &header[..3] != b"ID3" {
            return invalid("no ID3v2 tag");
        }
        let version = header[3];
        if !(2..=4).contains(&version) {
            return invalid("unknown ID3v2 version");
        }
        let flags = header[5];
        // Compression of the whole tag, which ID3v2.2 left undefined.
        if version == 2 && flags & 0x40 != 0 {
            return invalid("compressed ID3v2.2 tag");
        }
        let unsynchronisation = flags & 0x80 != 0;
        let footer = version > 2 && flags & 0x10 != 0;
        let size = unsynch(u32::from_be_bytes([header[6], header[7], header[8], header[9]]));

        let mut extended_size = 0;
        if version > 2 && flags & 0x40 != 0 {
            if version == 3 && unsynchronisation {
                let mut reader = UnsynchronizedStream::new(reader);
                extended_size = read_u32_be(&mut reader)?;
                skip_extended_header(&mut reader, extended_size)?;
            } else {
                extended_size = read_u32_be(reader)?;
                if version == 4 {
                    extended_size = unsynch(extended_size);
                }
                skip_extended_header(reader, extended_size)?;
            }
        }
        if extended_size > 0 && extended_size >= size {
            return invalid("ID3v2 extended header has a bad size");
        }
        Ok(Header { version, unsynchronisation, footer, size, extended_size })
    }

    /// The size with this header, as lofty counts it.
    pub(crate) fn full_size(&self) -> u64 {
        u64::from(self.size)
            + 10
            + u64::from(self.extended_size)
            + if self.footer { 10 } else { 0 }
    }
}

fn skip_extended_header<R: Read>(reader: &mut R, size: u32) -> Result<()> {
    if size < 6 {
        return invalid("ID3v2 extended header has a bad size");
    }
    read_u8(reader)?;
    let flags = read_u8(reader)?;
    if flags & 0x20 != 0 {
        let mut crc = [0u8; 6];
        reader.read_exact(&mut crc)?;
    }
    if flags & 0x10 != 0 {
        read_u8(reader)?;
        read_u8(reader)?;
    }
    Ok(())
}

/// Drops the zero that unsynchronisation puts after each 0xff.
struct UnsynchronizedStream<R> {
    reader: R,
    buf: Vec<u8>,
    available: usize,
    pos: usize,
    after_ff: bool,
}

impl<R: Read> UnsynchronizedStream<R> {
    fn new(reader: R) -> UnsynchronizedStream<R> {
        UnsynchronizedStream {
            reader,
            buf: vec![0u8; 8 * 1024],
            available: 0,
            pos: 0,
            after_ff: false,
        }
    }
}

impl<R: Read> Read for UnsynchronizedStream<R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let mut filled = 0;
        while filled < out.len() {
            if self.pos >= self.available {
                self.available = self.reader.read(self.buf.as_mut_slice())?;
                self.pos = 0;
            }
            if self.available == 0 {
                break;
            }
            let byte = self.buf[self.pos];
            self.pos += 1;
            if self.after_ff {
                self.after_ff = false;
                if byte == 0 {
                    continue;
                }
            }
            out[filled] = byte;
            filled += 1;
            self.after_ff = byte == 0xff;
        }
        Ok(filled)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct FrameFlags {
    tag_alter_preservation: bool,
    file_alter_preservation: bool,
    read_only: bool,
    grouping_identity: Option<u8>,
    compression: bool,
    encryption: Option<u8>,
    unsynchronisation: bool,
    data_length_indicator: Option<u32>,
}

impl FrameFlags {
    fn parse(flags: u16, version: Version) -> FrameFlags {
        let optional = |bit: u16| if flags & bit != 0 { Some(0) } else { None };
        if version == 4 {
            FrameFlags {
                tag_alter_preservation: flags & 0x4000 != 0,
                file_alter_preservation: flags & 0x2000 != 0,
                read_only: flags & 0x1000 != 0,
                grouping_identity: optional(0x0040),
                compression: flags & 0x0008 != 0,
                encryption: optional(0x0004),
                unsynchronisation: flags & 0x0002 != 0,
                data_length_indicator: if flags & 0x0001 != 0 { Some(0) } else { None },
            }
        } else {
            FrameFlags {
                tag_alter_preservation: flags & 0x8000 != 0,
                file_alter_preservation: flags & 0x4000 != 0,
                read_only: flags & 0x2000 != 0,
                grouping_identity: optional(0x0020),
                compression: flags & 0x0080 != 0,
                encryption: optional(0x0040),
                unsynchronisation: false,
                data_length_indicator: None,
            }
        }
    }
}

/// A frame, as far as the order of the pictures depends on it.
///
/// lofty replaces a frame that comes twice, and how it does that moves other frames. So all frames have
/// to be kept here, although only the pictures are wanted.
#[derive(Debug, Clone)]
struct Frame {
    id: String,
    /// What two frames have to share to be the same to lofty, beside their pictures.
    identity: Vec<u8>,
    /// `None` for the kinds of frame that are never called empty.
    empty: Option<bool>,
    content: Content,
}

#[derive(Debug, Clone, PartialEq)]
enum Content {
    Picture(Picture),
    Text(String),
    Time(TextEncoding, Timestamp),
    Other,
}

impl Frame {
    fn new(id: &str, empty: Option<bool>, content: Content, identity: &[&[u8]]) -> Frame {
        let mut all = Vec::new();
        for part in identity {
            all.extend_from_slice(&(part.len() as u64).to_le_bytes());
            all.extend_from_slice(part);
        }
        Frame { id: id.to_owned(), identity: all, empty, content }
    }

    fn time(id: &str, flags: FrameFlags, encoding: TextEncoding, time: Timestamp) -> Frame {
        let identity = format!("{:?} {:?} {:?}", flags, encoding, time);
        let content = Content::Time(encoding, time);
        Frame::new(id, None, content, &[b"time", identity.as_bytes()])
    }

    fn is_same(&self, other: &Frame) -> bool {
        if self.id != other.id || self.identity != other.identity {
            return false;
        }
        match (&self.content, &other.content) {
            (Content::Picture(a), Content::Picture(b)) => a == b,
            _ => true,
        }
    }
}

/// The frames of one or more tags, in lofty's order.
#[derive(Debug, Default)]
pub(crate) struct Id3v2 {
    frames: Vec<Frame>,
}

impl Id3v2 {
    /// Adds a frame at the end, in place of an equal one, which is returned.
    fn insert(&mut self, frame: Frame) -> Option<Frame> {
        const ONE_PER_TAG: [&str; 11] = [
            "MCDI", "ETCO", "MLLT", "SYTC", "RVRB", "PCNT", "RBUF", "POSS", "OWNE", "SEEK", "ASPI",
        ];
        let id = frame.id.as_str();
        let replaced = if ONE_PER_TAG.iter().any(|one| *one == id) {
            self.remove(id)
        } else {
            match self.frames.iter().position(|other| other.is_same(&frame)) {
                Some(at) => Some(self.frames.remove(at)),
                None => None,
            }
        };
        self.frames.push(frame);
        replaced
    }

    /// Removes the frames with this name and returns the first. The frames that were at the start
    /// change places with them, as they do in lofty.
    fn remove(&mut self, id: &str) -> Option<Frame> {
        let mut found = 0;
        for at in 0..self.frames.len() {
            if self.frames[at].id.as_str() == id {
                self.frames.swap(found, at);
                found += 1;
            }
        }
        let rest = self.frames.split_off(found);
        let removed = std::mem::replace(&mut self.frames, rest);
        removed.into_iter().next()
    }

    /// The first frame with this name, if it is text of four ASCII characters: two two-digit numbers.
    fn two_numbers(&self, id: &str) -> Option<(u8, u8)> {
        let frame = self.frames.iter().find(|frame| frame.id.as_str() == id)?;
        let Content::Text(text) = &frame.content else {
            return None;
        };
        if text.len() != 4 || !text.as_str().is_ascii() {
            return None;
        }
        let first = text.as_str()[..2].parse::<u8>().ok()?;
        let second = text.as_str()[2..].parse::<u8>().ok()?;
        Some((first, second))
    }

    /// Makes one date of the year, date and time that ID3v2.3 has in separate frames.
    fn merge_dates(&mut self) {
        let Some(year) = self.remove("TDRC") else {
            return;
        };
        let Content::Time(encoding, mut time) = year.content else {
            self.insert(year);
            return;
        };
        if time.month.is_some() {
            return;
        }
        time = Timestamp { year: time.year, ..Timestamp::default() };
        let date = self.two_numbers("TDAT");
        let mut clock = None;
        if let Some((day, month)) = date {
            time.day = Some(day);
            time.month = Some(month);
            clock = self.two_numbers("TIME");
            if let Some((hour, minute)) = clock {
                time.hour = Some(hour);
                time.minute = Some(minute);
            }
        }
        self.insert(Frame::time("TDRC", FrameFlags::default(), encoding, time));
        if date.is_some() {
            self.remove("TDAT");
        }
        if clock.is_some() {
            self.remove("TIME");
        }
    }

    /// Adds the frames of a tag found later in the file.
    pub(crate) fn append(&mut self, later: Id3v2) {
        for frame in later.frames {
            self.insert(frame);
        }
    }

    pub(crate) fn into_tag(self) -> Tag {
        let mut tag = Tag::new(TagType::Id3v2);
        for frame in self.frames {
            if let Content::Picture(picture) = frame.content {
                tag.push_picture(picture);
            }
        }
        tag
    }
}

/// Reads the tag that follows `header`, up to its end.
pub(crate) fn parse_id3v2<R: Read>(reader: &mut R, header: Header) -> Result<Id3v2> {
    let mut tag = Id3v2::default();
    let mut bytes = reader.take(u64::from(header.size - header.extended_size));
    if header.unsynchronisation && header.version < 4 {
        let mut stream = UnsynchronizedStream::new(&mut bytes);
        read_frames(&mut stream, header.version, false, &mut tag)?;
    } else {
        read_frames(&mut bytes, header.version, header.unsynchronisation, &mut tag)?;
    }
    // Padding, and anything after a bad frame.
    let left = bytes.limit();
    discard(&mut bytes, left)?;
    if header.version == 3 {
        tag.merge_dates();
    }
    Ok(tag)
}

fn read_frames(
    reader: &mut dyn Read,
    version: Version,
    unsynchronisation: bool,
    tag: &mut Id3v2,
) -> Result<()> {
    while read_frame(reader, version, unsynchronisation, tag)? {}
    Ok(())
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

/// The ID3v2.4 name of a frame, or `None` if no frame can be called this.
fn frame_id(bytes: &[u8], version: Version) -> Option<String> {
    let text = if version == 2 {
        match std::str::from_utf8(bytes) {
            Ok(text) => text,
            Err(_) => return None,
        }
    } else {
        match utf8_decode_str(bytes) {
            Ok(text) => text,
            Err(_) => return None,
        }
    };
    let mut id = text;
    if bytes.len() == 3 {
        for (old, new) in &UPGRADES {
            if *old == text {
                id = *new;
            }
        }
    } else if version == 3 {
        id = match text {
            "TORY" => "TDOR",
            "TYER" => "TDRC",
            "IPLS" => "TIPL",
            other => other,
        };
    }
    let valid = id.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
    if valid && (id.len() == 3 || id.len() == 4) { Some(id.to_owned()) } else { None }
}

/// Reads one frame. False means that there are no more.
fn read_frame(
    reader: &mut dyn Read,
    version: Version,
    unsynchronisation: bool,
    tag: &mut Id3v2,
) -> Result<bool> {
    let mut header = [0u8; 10];
    let header_len = if version == 2 { 6 } else { 10 };
    if reader.read_exact(&mut header[..header_len]).is_err() || header[0] == 0 {
        return Ok(false);
    }
    let mut size = if version == 2 {
        u32::from_be_bytes([0, header[3], header[4], header[5]])
    } else {
        u32::from_be_bytes([header[4], header[5], header[6], header[7]])
    };
    if version == 4 {
        size = unsynch(size);
    }
    // Some programs put ID3v2.2 names in ID3v2.3 tags.
    let short_name = version == 2 || (version == 3 && header[3] == 0);
    let id = frame_id(if short_name { &header[..3] } else { &header[..4] }, version);
    let Some(id) = id else {
        discard(reader, u64::from(size))?;
        return Ok(true);
    };
    let mut flags = if version == 2 {
        FrameFlags::default()
    } else {
        FrameFlags::parse(u16::from_be_bytes([header[8], header[9]]), version)
    };
    if unsynchronisation && version == 4 {
        flags.unsynchronisation = true;
    }
    if size == 0 {
        return Ok(true);
    }

    if flags.encryption.is_some() {
        flags.encryption = Some(read_u8(reader)?);
        size -= 1;
    }
    if flags.grouping_identity.is_some() {
        if size < 1 {
            return invalid("ID3v2 frame is too small");
        }
        flags.grouping_identity = Some(read_u8(reader)?);
        size -= 1;
    }
    if flags.data_length_indicator.is_some() || flags.compression {
        if size < 4 {
            return invalid("ID3v2 frame is too small");
        }
        flags.data_length_indicator = Some(unsynch(read_u32_be(reader)?));
        size -= 4;
    }
    if size == 0 {
        return invalid("ID3v2 frame is too small");
    }

    let mut content = reader.take(u64::from(size));
    let frame = RawFrame { id: id.as_str(), flags, version, size };
    match (flags.unsynchronisation, flags.compression) {
        (true, true) => {
            let mut stream = UnsynchronizedStream::new(content);
            frame.read(&mut ZlibDecoder::new(&mut stream), tag)?;
        }
        (true, false) => frame.read(&mut UnsynchronizedStream::new(content), tag)?,
        (false, true) => frame.read(&mut ZlibDecoder::new(&mut content), tag)?,
        (false, false) => frame.read(&mut content, tag)?,
    }
    Ok(true)
}

/// What the header of a frame says of it.
struct RawFrame<'a> {
    id: &'a str,
    flags: FrameFlags,
    version: Version,
    size: u32,
}

impl RawFrame<'_> {
    /// Reads the frame's content and adds it to the tag.
    ///
    /// Like lofty, this leaves what a frame has after its last field for the next frame to stumble on.
    fn read(&self, reader: &mut dyn Read, tag: &mut Id3v2) -> Result<()> {
        let frame = if self.flags.encryption.is_some() {
            if self.flags.data_length_indicator.is_none() {
                return invalid("encrypted ID3v2 frame has no data length indicator");
            }
            let data = read_vec(reader, self.size as usize)?;
            Some(self.binary(data.as_slice()))
        } else {
            self.parse(&mut *reader)?
        };
        let Some(frame) = frame else {
            // An empty frame is skipped, which reads the rest of it.
            discard(reader, u64::from(self.size))?;
            return Ok(());
        };
        let empty = frame.empty;
        if let Some(replaced) = tag.insert(frame) {
            // An empty frame does not replace one that is not.
            if empty == Some(true) && replaced.empty == Some(false) {
                tag.insert(replaced);
            }
        }
        Ok(())
    }

    fn flags_text(&self) -> String {
        format!("{:?}", self.flags)
    }

    fn binary(&self, data: &[u8]) -> Frame {
        let flags = self.flags_text();
        let identity: [&[u8]; 3] = [b"binary", flags.as_bytes(), data];
        Frame::new(self.id, Some(data.is_empty()), Content::Other, &identity)
    }

    /// Any frame that is the same as another if these bytes are.
    fn other(&self, empty: Option<bool>, identity: &[&[u8]]) -> Option<Frame> {
        Some(Frame::new(self.id, empty, Content::Other, identity))
    }

    fn picture(&self, reader: &mut dyn Read) -> Result<Frame> {
        let encoding = TextEncoding::from_u8(read_u8(reader)?)?;
        let mime_type = if self.version == 2 {
            let mut format = [0u8; 3];
            reader.read_exact(&mut format)?;
            match &format {
                b"PNG" => Some(MimeType::Png),
                b"JPG" => Some(MimeType::Jpeg),
                _ => return invalid("unexpected picture format"),
            }
        } else {
            let text = decode_terminated(reader, TextEncoding::Latin1, [0, 0])?;
            match text.text_or_none() {
                Some(text) => Some(MimeType::from_str(text.as_str())),
                None => None,
            }
        };
        let pic_type = PictureType::from_u8(read_u8(reader)?);
        let description = decode_terminated(reader, encoding, [0, 0])?.text_or_none();
        let mut data = Vec::new();
        reader.read_to_end(&mut data)?;
        let identity = format!("{:?} {:?}", self.flags, encoding);
        let empty = data.is_empty();
        let picture = Picture { pic_type, mime_type, description, data };
        Ok(Frame::new("APIC", Some(empty), Content::Picture(picture), &[identity.as_bytes()]))
    }

    /// Reads a frame that is not encrypted. `None` means that lofty would see no frame.
    fn parse(&self, reader: &mut dyn Read) -> Result<Option<Frame>> {
        let latin1 = TextEncoding::Latin1;
        Ok(match self.id {
            "APIC" => Some(self.picture(reader)?),
            "TXXX" => {
                let Ok(encoding) = read_u8(reader) else {
                    return Ok(None);
                };
                let encoding = self.encoding(encoding)?;
                let description = decode_terminated(reader, encoding, [0, 0])?;
                let text = if encoding == TextEncoding::Utf16 {
                    decode_rest_like(reader, description.bom)?
                } else {
                    decode_rest(reader, encoding)?.content
                };
                self.other(Some(text.is_empty()), &[b"text", description.content.as_bytes()])
            }
            "WXXX" => {
                let Ok(encoding) = read_u8(reader) else {
                    return Ok(None);
                };
                let encoding = self.encoding(encoding)?;
                let description = decode_terminated(reader, encoding, [0, 0])?.content;
                let link = decode_rest(reader, latin1)?.content;
                self.other(Some(link.is_empty()), &[b"link", description.as_bytes()])
            }
            "COMM" | "USLT" => {
                let Ok(encoding) = read_u8(reader) else {
                    return Ok(None);
                };
                let encoding = self.encoding(encoding)?;
                let mut language = [0u8; 3];
                reader.read_exact(&mut language)?;
                let description = decode_terminated(reader, encoding, [0, 0])?;
                let text = if encoding == TextEncoding::Utf16 && description.bom != [0, 0] {
                    utf16_decode_terminated(reader, description.bom == [0xfe, 0xff])?
                } else {
                    decode_rest(reader, encoding)?.content
                };
                let identity = [b"text", language.as_slice(), description.content.as_bytes()];
                self.other(Some(text.is_empty()), &identity)
            }
            "TIPL" | "TMCL" => self.pairs(reader)?,
            "UFID" => {
                let owner = decode_terminated(reader, latin1, [0, 0])?.content;
                let identifier = read_all(reader)?;
                self.other(Some(identifier.is_empty()), &[b"owner", owner.as_bytes()])
            }
            "RVA2" => {
                let name = decode_terminated(reader, latin1, [0, 0])?.content;
                while read_u8(reader).is_ok() {
                    read_u16_be(reader)?;
                    let peak_bits = read_u8(reader)?;
                    read_vec(reader, usize::from(peak_bits).div_ceil(8))?;
                }
                self.other(None, &[b"name", name.as_bytes()])
            }
            "OWNE" => {
                let Ok(encoding) = read_u8(reader) else {
                    return Ok(None);
                };
                let encoding = TextEncoding::from_u8(encoding)?;
                decode_terminated(reader, latin1, [0, 0])?;
                let mut date = [0u8; 8];
                reader.read_exact(&mut date)?;
                utf8_decode_str(&date)?;
                decode_rest(reader, encoding)?;
                self.other(None, &[])
            }
            "ETCO" => {
                let Ok(format) = read_u8(reader) else {
                    return Ok(None);
                };
                if format != 1 && format != 2 {
                    return invalid("bad timestamp format");
                }
                let mut empty = true;
                while read_u8(reader).is_ok() {
                    read_u32_be(reader)?;
                    empty = false;
                }
                self.other(Some(empty), &[])
            }
            "PRIV" => {
                let owner = decode_terminated(reader, latin1, [0, 0])?.content;
                let data = read_all(reader)?;
                let flags = self.flags_text();
                let identity = [b"private", flags.as_bytes(), owner.as_bytes(), data.as_slice()];
                self.other(Some(data.is_empty()), &identity)
            }
            "TDEN" | "TDOR" | "TDRC" | "TDRL" | "TDTG" => {
                let encoding = TextEncoding::from_u8(read_u8(reader)?)?;
                let text = decode_rest(reader, encoding)?.content;
                match Timestamp::parse(text.as_bytes())? {
                    Some(time) => Some(Frame::time(self.id, self.flags, encoding, time)),
                    None => None,
                }
            }
            "POPM" => {
                let email = decode_terminated(reader, latin1, [0, 0])?.content;
                read_u8(reader)?;
                read_all(reader)?;
                self.other(None, &[b"email", email.as_bytes()])
            }
            "CHAP" => {
                self.not_in_v2()?;
                let name = decode_terminated(reader, latin1, [0, 0])?.content;
                for _ in 0..4 {
                    read_u32_be(reader)?;
                }
                // Pictures in here belong to the chapter.
                read_frames(reader, self.version, false, &mut Id3v2::default())?;
                self.other(None, &[b"name", name.as_bytes()])
            }
            "CTOC" => {
                self.not_in_v2()?;
                let name = decode_terminated(reader, latin1, [0, 0])?.content;
                read_u8(reader)?;
                let entries = read_u8(reader)?;
                for _ in 0..entries {
                    decode_terminated(reader, latin1, [0, 0])?;
                }
                read_frames(reader, self.version, false, &mut Id3v2::default())?;
                self.other(None, &[b"name", name.as_bytes()])
            }
            id if id.starts_with('T') || matches!(id, "GRP1" | "MVNM" | "MVIN") => {
                let Ok(encoding) = read_u8(reader) else {
                    return Ok(None);
                };
                let encoding = self.encoding(encoding)?;
                let text = decode_rest(reader, encoding)?.content;
                Some(Frame::new(id, Some(text.is_empty()), Content::Text(text), &[b"text"]))
            }
            id if id.starts_with('W') => {
                let link = decode_terminated(reader, latin1, [0, 0])?;
                if link.bytes_read == 0 {
                    return Ok(None);
                }
                self.other(Some(link.content.is_empty()), &[b"link"])
            }
            _ => Some(self.binary(read_all(reader)?.as_slice())),
        })
    }

    fn pairs(&self, reader: &mut dyn Read) -> Result<Option<Frame>> {
        let encoding = self.encoding(read_u8(reader)?)?;
        let first = decode_terminated(reader, encoding, [0, 0])?;
        if first.bytes_read == 0 {
            return Ok(None);
        }
        let bom = if encoding == TextEncoding::Utf16 { first.bom } else { [0, 0] };
        let mut texts = vec![first.content];
        texts.push(decode_terminated(reader, encoding, bom)?.content);
        loop {
            let key = decode_terminated(reader, encoding, bom)?;
            let value = decode_terminated(reader, encoding, bom)?;
            if key.bytes_read == 0 || value.bytes_read == 0 {
                break;
            }
            texts.push(key.content);
            texts.push(value.content);
        }
        let identity = format!("{:?} {:?} {:?}", self.flags, encoding, texts);
        Ok(self.other(Some(false), &[b"pairs", identity.as_bytes()]))
    }

    fn encoding(&self, byte: u8) -> Result<TextEncoding> {
        if self.version == 2 && byte > 1 {
            return invalid("ID3v2.2 only supports Latin-1 and UTF-16 encodings");
        }
        TextEncoding::from_u8(byte)
    }

    fn not_in_v2(&self) -> Result<()> {
        if self.version == 2 { invalid("frame is not in ID3v2.2") } else { Ok(()) }
    }
}

/// UTF-16 to the end, in the byte order of an earlier text if it does not give its own.
fn decode_rest_like(reader: &mut dyn Read, mut bom: [u8; 2]) -> Result<String> {
    let text = read_all(reader)?;
    if text.is_empty() {
        return Ok(String::new());
    }
    if text.starts_with(&[0xff, 0xfe]) || text.starts_with(&[0xfe, 0xff]) {
        bom = [text[0], text[1]];
    }
    if bom == [0, 0] {
        return invalid("UTF-16 string has no byte order mark");
    }
    utf16_decode(text.as_slice(), bom == [0xfe, 0xff])
}

fn read_all(reader: &mut dyn Read) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    reader.read_to_end(&mut data)?;
    Ok(data)
}

/// Reads the tag at the reader's position, if there is one, and stops after it.
pub(crate) fn find_id3v2<R: Read + Seek>(reader: &mut R) -> Result<Option<(Header, Vec<u8>)>> {
    let start = position(reader)?;
    let Ok(header) = Header::parse(reader) else {
        reader.seek(SeekFrom::Start(start))?;
        return Ok(None);
    };
    let content = read_vec(reader, header.size as usize)?;
    if header.footer {
        reader.seek(SeekFrom::Current(10))?;
    }
    Ok(Some((header, content)))
}

/// Finds a tag that starts within the next `window` bytes; the reader stops after its header.
pub(crate) fn find_id3v2_header_in_junk<R: Read + Seek>(
    reader: &mut R,
    window: u64,
) -> Result<Option<Header>> {
    let start = position(reader)?;
    let mut last = [0u8; 3];
    let mut found = false;
    let mut left = window;
    while left > 0 {
        let byte = match read_u8(reader) {
            Ok(byte) => byte,
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(e.into()),
        };
        left -= 1;
        last = [last[1], last[2], byte];
        if &last == b"ID3" {
            found = true;
            break;
        }
    }
    if found {
        reader.seek(SeekFrom::Current(-3))?;
        if let Ok(header) = Header::parse(reader) {
            return Ok(Some(header));
        }
    }
    reader.seek(SeekFrom::Start(start))?;
    Ok(None)
}

/// Whether the file ends in an ID3v1 tag. The reader stops before it, or at the end.
pub(crate) fn find_id3v1<R: Read + Seek>(reader: &mut R) -> Result<bool> {
    if reader.seek(SeekFrom::End(-128)).is_err() {
        reader.seek(SeekFrom::End(0))?;
        return Ok(false);
    }
    let mut marker = [0u8; 3];
    reader.read_exact(&mut marker)?;
    if &marker != b"TAG" {
        reader.seek(SeekFrom::End(0))?;
        return Ok(false);
    }
    reader.seek(SeekFrom::End(-128))?;
    Ok(true)
}

/// Steps back over a Lyrics3v2 tag that ends here, and gives its size.
pub(crate) fn skip_lyrics3v2<R: Read + Seek>(reader: &mut R) -> Result<u32> {
    reader.seek(SeekFrom::Current(-15))?;
    let mut end = [0u8; 15];
    reader.read_exact(&mut end)?;
    if &end[7..] != b"LYRICS200" {
        return Ok(0);
    }
    let Ok(size) = utf8_decode_str(&end[..7])?.parse::<u32>() else {
        return invalid("Lyrics3v2 tag has a bad size");
    };
    reader.seek(SeekFrom::Current(-i64::from(size + 15)))?;
    Ok(size)
}
