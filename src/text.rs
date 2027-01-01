//! The text encodings of ID3v2.

use std::io::Read;

use crate::error::{LoftyError, Result, invalid};
use crate::util::read_u8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TextEncoding {
    Latin1,
    Utf16,
    Utf16Be,
    Utf8,
}

impl TextEncoding {
    pub(crate) fn from_u8(value: u8) -> Result<TextEncoding> {
        match value {
            0 => Ok(TextEncoding::Latin1),
            1 => Ok(TextEncoding::Utf16),
            2 => Ok(TextEncoding::Utf16Be),
            3 => Ok(TextEncoding::Utf8),
            _ => invalid("ID3v2 frame specifies invalid text encoding"),
        }
    }
}

pub(crate) struct Decoded {
    pub(crate) content: String,
    pub(crate) bytes_read: usize,
    /// The byte order mark, if the text was UTF-16 and not empty.
    pub(crate) bom: [u8; 2],
}

impl Decoded {
    fn empty(bytes_read: usize) -> Decoded {
        Decoded { content: String::new(), bytes_read, bom: [0, 0] }
    }

    pub(crate) fn text_or_none(self) -> Option<String> {
        if self.content.as_str().is_empty() { None } else { Some(self.content) }
    }
}

/// Text up to its terminator. `bom` is the byte order to use for UTF-16, or zeros to read a mark.
pub(crate) fn decode_terminated(
    reader: &mut dyn Read,
    encoding: TextEncoding,
    bom: [u8; 2],
) -> Result<Decoded> {
    let (bytes, terminator_len) = read_to_terminator(reader, encoding);
    if bytes.is_empty() {
        return Ok(Decoded::empty(terminator_len));
    }
    let bytes_read = bytes.len() + terminator_len;
    decode(bytes, bytes_read, encoding, bom)
}

/// All the text that is left.
pub(crate) fn decode_rest(
    reader: &mut dyn Read,
    encoding: TextEncoding,
) -> Result<Decoded> {
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes)?;
    if bytes.is_empty() {
        return Ok(Decoded::empty(0));
    }
    let bytes_read = bytes.len();
    decode(bytes, bytes_read, encoding, [0, 0])
}

fn decode(
    bytes: Vec<u8>,
    bytes_read: usize,
    encoding: TextEncoding,
    given_bom: [u8; 2],
) -> Result<Decoded> {
    let mut bom = [0u8; 2];
    let content = match encoding {
        TextEncoding::Latin1 => latin1_decode(bytes.as_slice()),
        TextEncoding::Utf16 => {
            if bytes.len() < 2 {
                return invalid("UTF-16 string has an invalid length (< 2)");
            }
            if bytes.len() % 2 != 0 {
                return invalid("UTF-16 string has an odd length");
            }
            bom = if given_bom == [0, 0] { [bytes[0], bytes[1]] } else { given_bom };
            match bom {
                [0xfe, 0xff] => utf16_decode(bytes.as_slice(), true)?,
                [0xff, 0xfe] => utf16_decode(bytes.as_slice(), false)?,
                _ => return invalid("UTF-16 string has an invalid byte order mark"),
            }
        }
        TextEncoding::Utf16Be => utf16_decode(bytes.as_slice(), true)?,
        TextEncoding::Utf8 => utf8_decode(bytes)?,
    };
    Ok(Decoded { content, bytes_read, bom })
}

fn read_to_terminator(
    reader: &mut dyn Read,
    encoding: TextEncoding,
) -> (Vec<u8>, usize) {
    let mut text = Vec::new();
    let mut terminator_len = 0;
    match encoding {
        TextEncoding::Latin1 | TextEncoding::Utf8 => {
            while let Ok(byte) = read_u8(reader) {
                if byte == 0 {
                    terminator_len = 1;
                    break;
                }
                text.push(byte);
            }
        }
        TextEncoding::Utf16 | TextEncoding::Utf16Be => loop {
            let first = read_u8(reader);
            let second = read_u8(reader);
            let (Ok(first), Ok(second)) = (first, second) else {
                break;
            };
            if first == 0 && second == 0 {
                terminator_len = 2;
                break;
            }
            text.push(first);
            text.push(second);
        },
    }
    (text, terminator_len)
}

pub(crate) fn latin1_decode(bytes: &[u8]) -> String {
    let mut text = String::new();
    for byte in without_end_nulls(bytes) {
        text.push(*byte as char);
    }
    text
}

fn without_end_nulls(bytes: &[u8]) -> &[u8] {
    let mut len = bytes.len();
    while len > 0 && bytes[len - 1] == 0 {
        len -= 1;
    }
    &bytes[..len]
}

/// The text without the nulls at its end.
pub(crate) fn utf8_decode(bytes: Vec<u8>) -> Result<String> {
    match utf8_decode_str(bytes.as_slice()) {
        Ok(text) => Ok(text.to_owned()),
        Err(e) => Err(e),
    }
}

pub(crate) fn utf8_decode_str(bytes: &[u8]) -> Result<&str> {
    match std::str::from_utf8(without_end_nulls(bytes)) {
        Ok(text) => Ok(text),
        Err(_) => Err(LoftyError::Invalid("failed to decode UTF-8 sequence")),
    }
}

/// UTF-16 with any byte order marks in it left out.
pub(crate) fn utf16_decode(bytes: &[u8], big_endian: bool) -> Result<String> {
    let mut words = Vec::new();
    for pair in bytes.chunks_exact(2) {
        let pair = [pair[0], pair[1]];
        if pair == [0xff, 0xfe] || pair == [0xfe, 0xff] {
            continue;
        }
        words.push(if big_endian { u16::from_be_bytes(pair) } else { u16::from_le_bytes(pair) });
    }
    while words.last() == Some(&0) {
        words.pop();
    }
    match String::from_utf16(words.as_slice()) {
        Ok(text) => Ok(text),
        Err(_) => invalid("failed to decode UTF-16 sequence"),
    }
}

/// UTF-16 up to its terminator, in the given byte order unless it has a mark.
pub(crate) fn utf16_decode_terminated(
    reader: &mut dyn Read,
    big_endian: bool,
) -> Result<String> {
    let (text, _) = read_to_terminator(reader, TextEncoding::Utf16);
    if text.starts_with(&[0xff, 0xfe]) {
        utf16_decode(&text[2..], false)
    } else if text.starts_with(&[0xfe, 0xff]) {
        utf16_decode(&text[2..], true)
    } else {
        utf16_decode(text.as_slice(), big_endian)
    }
}
