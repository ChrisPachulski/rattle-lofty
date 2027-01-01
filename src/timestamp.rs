//! The dates of ID3v2.4, which can be wrong enough to spoil a file.

use crate::error::{Result, invalid};

const SEPARATORS: &[u8] = b"-.T:";
const MAX_LENGTH: usize = 19;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Timestamp {
    pub(crate) year: u16,
    pub(crate) month: Option<u8>,
    pub(crate) day: Option<u8>,
    pub(crate) hour: Option<u8>,
    pub(crate) minute: Option<u8>,
    pub(crate) second: Option<u8>,
}

impl Timestamp {
    /// Reads as many parts as there are. `None` means that there is not even a year.
    pub(crate) fn parse(text: &[u8]) -> Result<Option<Timestamp>> {
        if text.is_empty() {
            return Ok(None);
        }
        let mut start = 0;
        while text[start].is_ascii_whitespace() {
            start += 1;
            if start == text.len() {
                return invalid("timestamp is blank");
            }
        }
        let end = text.len().min(start + MAX_LENGTH);
        let mut content = &text[start..end];
        let separated = content.iter().any(|b| *b != b'T' && SEPARATORS.contains(b));

        let mut time = Timestamp::default();
        match segment(&mut content, 4, None)? {
            Some((year, 4)) => time.year = year,
            _ => return Ok(None),
        }
        // Month, day, hour, minute and second. Only the hour always has its separator.
        let parts: [(&[u8], bool); 5] = [
            (b"-.", separated),
            (b"-.", separated),
            (b"T", true),
            (b":", separated),
            (b":", separated),
        ];
        let mut values = [None; 5];
        for (at, (separators, needed)) in parts.iter().enumerate() {
            let separators = if *needed { Some(*separators) } else { None };
            let Some((value, _)) = segment(&mut content, 2, separators)? else {
                break;
            };
            values[at] = Some(value as u8);
        }
        [time.month, time.day, time.hour, time.minute, time.second] = values;
        Ok(Some(time))
    }
}

/// Reads a number of up to `size` digits, and gives it with the bytes it took. `None` means that
/// nothing more can be read, which is fine.
fn segment(
    content: &mut &[u8],
    size: usize,
    separators: Option<&[u8]>,
) -> Result<Option<(u16, usize)>> {
    if content.is_empty() {
        return Ok(None);
    }
    if let Some(separators) = separators {
        let byte = content[0];
        *content = &content[1..];
        if !separators.contains(&byte) {
            return Ok(None);
        }
    }
    if content.len() < size {
        return Ok(None);
    }
    let mut used = 0;
    let mut number: Option<u16> = None;
    for byte in &content[..size] {
        if *byte == b' ' {
            used += 1;
            continue;
        }
        if !byte.is_ascii_digit() {
            // A missing digit, if this is the next separator.
            if separators.is_some() && SEPARATORS.contains(byte) {
                break;
            }
            return invalid("unexpected character in timestamp");
        }
        number = Some(number.unwrap_or(0) * 10 + u16::from(*byte - b'0'));
        used += 1;
    }
    let Some(number) = number else {
        return Ok(None);
    };
    *content = &content[used..];
    Ok(Some((number, used)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Result<Option<Timestamp>> {
        Timestamp::parse(text.as_bytes())
    }

    #[test]
    fn dates() {
        let full = Timestamp {
            year: 2021,
            month: Some(3),
            day: Some(4),
            hour: Some(5),
            minute: Some(6),
            second: Some(7),
        };
        assert_eq!(parse("2021-03-04T05:06:07").unwrap(), Some(full));
        assert_eq!(parse("20210304T050607").unwrap(), Some(full));
        let day = Timestamp { hour: None, minute: None, second: None, ..full };
        assert_eq!(parse("  2021-3-04").unwrap(), Some(day));
        let year = Timestamp { month: None, day: None, ..day };
        assert_eq!(parse("2021").unwrap(), Some(year));
        assert_eq!(parse("").unwrap(), None);
        assert_eq!(parse("202").unwrap(), None);
        for bad in ["   ", "abcd", "2021-ab"] {
            assert!(parse(bad).is_err(), "{}", bad);
        }
    }
}
