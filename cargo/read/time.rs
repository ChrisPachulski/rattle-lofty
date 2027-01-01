// Written by twins.pl from src/read/time.rt: change that one.
//! The dates of ID3v2.4, which the other formats have too.

use std::fmt;

use crate::error::{Result, invalid};
use crate::read::bytes::rest;

const MAX_LENGTH: usize = 19;

/// A date, as far as it is known.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Timestamp {
    pub year: u16,
    pub month: Option<u8>,
    pub day: Option<u8>,
    pub hour: Option<u8>,
    pub minute: Option<u8>,
    pub second: Option<u8>,
}

fn is_separator(byte: u8) -> bool {
    byte == b'-' || byte == b'.' || byte == b'T' || byte == b':'
}

impl Timestamp {
    pub(crate) fn of_year(year: u16) -> Timestamp {
        Timestamp { year, month: None, day: None, hour: None, minute: None, second: None }
    }

    /// Whether there can be such a time, with no part missing before another.
    pub(crate) fn is_valid(&self) -> bool {
        let fits = |part: Option<u8>, limit: u8, has_parent: bool| match part {
            Some(part) => has_parent && part <= limit,
            None => true,
        };
        self.year <= 9999
            && fits(self.month, 12, true)
            && fits(self.day, 31, self.month.is_some())
            && fits(self.hour, 23, self.day.is_some())
            && fits(self.minute, 59, self.hour.is_some())
            && fits(self.second, 59, self.minute.is_some())
    }

    /// What `Display` shows, if the year has no more than four digits.
    pub(crate) fn to_text(&self) -> String {
        let mut text = String::new();
        push_two(&mut text, (self.year / 100) as u8);
        push_two(&mut text, (self.year % 100) as u8);
        let parts = [(self.month, '-'), (self.day, '-'), (self.hour, 'T'), (self.minute, ':'), (self.second, ':')];
        for (part, separator) in parts {
            let Some(part) = part else {
                break;
            };
            text.push(separator);
            push_two(&mut text, part);
        }
        text
    }

    /// Reads as many parts as there are. `None` means that there is not even a year.
    pub(crate) fn parse(text: &[u8]) -> Result<Option<Timestamp>> {
        if text.is_empty() {
            return Ok(None);
        }
        let mut start = 0;
        for _ in 0..text.len() {
            if start < text.len() && text[start].is_ascii_whitespace() {
                start += 1;
            }
        }
        if start >= text.len() {
            return invalid("timestamp is blank");
        }
        let text = rest(text, start);
        let content = if text.len() > MAX_LENGTH { &text[..MAX_LENGTH] } else { text };
        let mut separated = false;
        for &byte in content {
            separated |= byte != b'T' && is_separator(byte);
        }

        let year = match segment(content, 4, false, 0, 0)? {
            Some((year, 4, _)) => year,
            _ => return Ok(None),
        };
        let mut time = Timestamp::of_year(year);
        // Only the hour always has its separator.
        let Some((month, _, after)) = segment(rest(content, 4), 2, separated, b'-', b'.')? else {
            return Ok(Some(time));
        };
        time.month = Some(month as u8);
        let Some((day, _, after)) = segment(after, 2, separated, b'-', b'.')? else {
            return Ok(Some(time));
        };
        time.day = Some(day as u8);
        let Some((hour, _, after)) = segment(after, 2, true, b'T', b'T')? else {
            return Ok(Some(time));
        };
        time.hour = Some(hour as u8);
        let Some((minute, _, after)) = segment(after, 2, separated, b':', b':')? else {
            return Ok(Some(time));
        };
        time.minute = Some(minute as u8);
        let Some((second, _, _)) = segment(after, 2, separated, b':', b':')? else {
            return Ok(Some(time));
        };
        time.second = Some(second as u8);
        Ok(Some(time))
    }
}

/// Adds two digits.
fn push_two(text: &mut String, number: u8) {
    text.push((b'0' + number / 10 % 10) as char);
    text.push((b'0' + number % 10) as char);
}

/// Reads a number of up to `size` digits, after one of two separators if it `needs` one. Gives it with the
/// number of bytes that it took and what comes after those. `None` means that nothing more can be read, which is fine.
fn segment(
    content: &[u8],
    size: usize,
    needs: bool,
    one: u8,
    other: u8,
) -> Result<Option<(u16, usize, &[u8])>> {
    if content.is_empty() {
        return Ok(None);
    }
    if needs && content[0] != one && content[0] != other {
        return Ok(None);
    }
    let content = rest(content, if needs { 1 } else { 0 });
    if content.len() < size {
        return Ok(None);
    }
    let mut used = 0;
    let mut found = false;
    let mut number = 0u16;
    for at in 0..size {
        let byte = content[at];
        if byte == b' ' {
            used = at + 1;
            continue;
        }
        if byte < b'0' || byte > b'9' {
            // A missing digit, if this is the next separator.
            if needs && is_separator(byte) {
                break;
            }
            return invalid("unexpected character in timestamp");
        }
        number = number.wrapping_mul(10).wrapping_add((byte - b'0') as u16);
        found = true;
        used = at + 1;
    }
    if !found {
        return Ok(None);
    }
    Ok(Some((number, used, rest(content, used))))
}

/// As ID3v2.4 writes it: `2021-03-04T05:06:07`, up to the first part that is not known.
impl fmt::Display for Timestamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}", self.year)?;
        for (separator, part) in
            [("-", self.month), ("-", self.day), ("T", self.hour), (":", self.minute), (":", self.second)]
        {
            let Some(part) = part else { break };
            write!(f, "{}{:02}", separator, part)?;
        }
        Ok(())
    }
}
