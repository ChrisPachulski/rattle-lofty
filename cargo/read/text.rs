// Written by twins.pl from src/read/text.rt: change that one.
//! Text in the encodings that tags have.

use crate::error::{Result, invalid};
use crate::read::bytes::{byte, part, rest, same, starts_with};

/// What is left without the nulls at the end.
pub fn without_end_nulls(bytes: &[u8]) -> &[u8] {
    let mut len = bytes.len();
    for _ in 0..bytes.len() {
        if len == 0 || byte(bytes, len - 1) != 0 {
            break;
        }
        len -= 1;
    }
    part(bytes, 0, len)
}

/// UTF-8 without the nulls at its end.
pub fn utf8_decode(bytes: &[u8]) -> Result<String> {
    match std::str::from_utf8(without_end_nulls(bytes)) {
        Ok(text) => Ok(String::from(text)),
        Err(_) => invalid("failed to decode UTF-8 sequence"),
    }
}

/// The same for bytes that nothing else needs, which become the text.
pub fn utf8_from(bytes: Vec<u8>) -> Result<String> {
    let mut bytes = bytes;
    let len = without_end_nulls(bytes.as_slice()).len();
    bytes.truncate(len);
    match String::from_utf8(bytes) {
        Ok(text) => Ok(text),
        Err(_) => invalid("failed to decode UTF-8 sequence"),
    }
}

/// Latin-1, in which each byte is a character, without the nulls at its end.
pub fn latin1_decode(bytes: &[u8]) -> String {
    let mut text = String::new();
    for &byte in without_end_nulls(bytes) {
        text.push(byte as char);
    }
    text
}

/// UTF-16 with any byte order marks in it, and the nulls at its end, left out.
pub fn utf16_decode(bytes: &[u8], big_endian: bool) -> Result<String> {
    let mut words = Vec::new();
    for at in 0..bytes.len() / 2 {
        let &[first, second] = part(bytes, at * 2, 2) else {
            break;
        };
        if first == 0xff && second == 0xfe || first == 0xfe && second == 0xff {
            continue;
        }
        words.push(if big_endian { u16::from_be_bytes([first, second]) } else { u16::from_le_bytes([first, second]) });
    }
    // The nulls wait here for something to come after them.
    let mut nulls = 0usize;
    let mut text = String::new();
    let mut high = 0u16;
    for &word in &words {
        if high != 0 {
            if word < 0xdc00 || word > 0xdfff {
                return invalid("failed to decode UTF-16 sequence");
            }
            let code = 0x1_0000 + ((high & 0x3ff) as u32 * 1024) + (word & 0x3ff) as u32;
            text.push(char::from_u32(code).unwrap_or(' '));
            high = 0;
            continue;
        }
        if word == 0 {
            nulls = nulls.saturating_add(1);
            continue;
        }
        for _ in 0..nulls {
            text.push('\0');
        }
        nulls = 0;
        if word >= 0xd800 && word <= 0xdbff {
            high = word;
        } else {
            match char::from_u32(word as u32) {
                Some(letter) => text.push(letter),
                None => return invalid("failed to decode UTF-16 sequence"),
            }
        }
    }
    if high != 0 {
        return invalid("failed to decode UTF-16 sequence");
    }
    Ok(text)
}

/// UTF-16 that ends at a null, in this byte order unless it has a mark.
pub fn utf16_decode_marked(text: &[u8], big_endian: bool) -> Result<String> {
    if starts_with(text, b"\xff\xfe") {
        utf16_decode(rest(text, 2), false)
    } else if starts_with(text, b"\xfe\xff") {
        utf16_decode(rest(text, 2), true)
    } else {
        utf16_decode(text, big_endian)
    }
}

/// A copy of some of a string's bytes, cut where no character is.
pub fn text_of(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => String::from(text),
        Err(_) => String::new(),
    }
}

/// The pieces between these bytes, which are ASCII.
pub fn pieces(text: &[u8], separator: u8) -> Vec<String> {
    let mut found = Vec::new();
    let mut start = 0;
    for at in 0..text.len() {
        if text[at] == separator && start <= at {
            found.push(text_of(&text[start..at]));
            start = at + 1;
        }
    }
    found.push(text_of(rest(text, start)));
    found
}

/// The encodings of ID3v2.
#[derive(Clone, Copy)]
pub enum Encoding {
    Latin1,
    Utf16,
    Utf16Be,
    Utf8,
}

impl Encoding {
    pub fn from_u8(value: u8) -> Result<Encoding> {
        match value {
            0 => Ok(Encoding::Latin1),
            1 => Ok(Encoding::Utf16),
            2 => Ok(Encoding::Utf16Be),
            3 => Ok(Encoding::Utf8),
            _ => invalid("ID3v2 frame specifies invalid text encoding"),
        }
    }

    pub fn number(self) -> u8 {
        match self {
            Encoding::Latin1 => 0,
            Encoding::Utf16 => 1,
            Encoding::Utf16Be => 2,
            Encoding::Utf8 => 3,
        }
    }

    pub fn is_utf16(self) -> bool {
        self.number() == 1
    }
}

pub struct Decoded {
    pub content: String,
    /// The byte order mark, if the text was UTF-16 and not empty.
    pub bom: [u8; 2],
}

/// Decodes a text. `bom` is the byte order of UTF-16, or zeros if the text gives it.
pub fn decode(bytes: &[u8], encoding: Encoding, bom: [u8; 2]) -> Result<Decoded> {
    if bytes.is_empty() {
        return Ok(Decoded { content: String::new(), bom: [0, 0] });
    }
    let mut used = [0u8, 0];
    let content = match encoding {
        Encoding::Latin1 => latin1_decode(bytes),
        Encoding::Utf16 => {
            if bytes.len() % 2 != 0 {
                return invalid("UTF-16 string has an odd length");
            }
            used = if bom[0] == 0 && bom[1] == 0 { [byte(bytes, 0), byte(bytes, 1)] } else { bom };
            if same(used.as_slice(), b"\xfe\xff") {
                utf16_decode(bytes, true)?
            } else if same(used.as_slice(), b"\xff\xfe") {
                utf16_decode(bytes, false)?
            } else {
                return invalid("UTF-16 string has an invalid byte order mark");
            }
        }
        Encoding::Utf16Be => utf16_decode(bytes, true)?,
        Encoding::Utf8 => utf8_decode(bytes)?,
    };
    Ok(Decoded { content, bom: used })
}
