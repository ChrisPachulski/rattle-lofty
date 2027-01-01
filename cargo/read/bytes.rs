// Written by twins.pl from src/read/bytes.rt: change that one.
//! Small things that several formats need.

/// Whether two names are the same but for the case of ASCII letters.
pub fn same_letters(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    for at in 0..a.len() {
        if !a[at].eq_ignore_ascii_case(&b[at]) {
            return false;
        }
    }
    true
}

pub fn starts_with(data: &[u8], start: &[u8]) -> bool {
    if data.len() < start.len() {
        return false;
    }
    for at in 0..start.len() {
        if data[at] != start[at] {
            return false;
        }
    }
    true
}

pub fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && starts_with(a, b)
}

/// The bytes from `at` on, and none if that is past the end.
pub fn rest(data: &[u8], at: usize) -> &[u8] {
    if at <= data.len() { &data[at..] } else { &[] }
}

/// Up to `count` bytes from `at` on.
pub fn part(data: &[u8], at: usize, count: usize) -> &[u8] {
    let data = rest(data, at);
    if count <= data.len() { &data[..count] } else { data }
}

/// The byte at this place, or 0 past the end.
pub fn byte(data: &[u8], at: usize) -> u8 {
    if at < data.len() {
        return data[at];
    }
    0
}

pub fn u32_be(data: &[u8], at: usize) -> Option<u32> {
    match part(data, at, 4) {
        &[a, b, c, d] => Some(u32::from_be_bytes([a, b, c, d])),
        _ => None,
    }
}

pub fn u32_le(data: &[u8], at: usize) -> Option<u32> {
    match part(data, at, 4) {
        &[a, b, c, d] => Some(u32::from_le_bytes([a, b, c, d])),
        _ => None,
    }
}

/// Takes the unsynchronisation bits out of an ID3v2 size.
pub fn unsynch(n: u32) -> u32 {
    ((n & 0x7f00_0000) >> 3) | ((n & 0x7f_0000) >> 2) | ((n & 0x7f00) >> 1) | (n & 0x7f)
}

/// The quotient, to the nearest whole number. Like lofty's in a release build, this wraps; it is 0 for a divisor
/// of 0, which no caller has.
pub fn div_round(a: u64, b: u64) -> u64 {
    a.wrapping_add(b / 2).checked_div(b).unwrap_or(0)
}

/// Kilobits per second, from bytes and milliseconds.
pub fn bitrate(bytes: u64, millis: u64) -> u32 {
    bytes.wrapping_mul(8).checked_div(millis).unwrap_or(0) as u32
}

fn base64_value(symbol: u8) -> Option<u32> {
    match symbol {
        b'A'..=b'Z' => Some((symbol - b'A') as u32),
        b'a'..=b'z' => Some((symbol - b'a') as u32 + 26),
        b'0'..=b'9' => Some((symbol - b'0') as u32 + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

/// Base64 with its padding, as data-encoding's `BASE64` reads it: no other characters, no stray bits, and more
/// groups may follow a padded one.
pub fn base64_decode(input: &[u8]) -> Option<Vec<u8>> {
    if input.len() % 4 != 0 {
        return None;
    }
    let mut out = Vec::new();
    for group in 0..input.len() / 4 {
        let &[a, b, c, d] = part(input, group * 4, 4) else { return None };
        let symbols = if d != b'=' {
            4
        } else if c != b'=' {
            3
        } else {
            2
        };
        let first = base64_value(a)? << 18 | base64_value(b)? << 12;
        let third = if symbols > 2 { base64_value(c)? << 6 } else { 0 };
        let fourth = if symbols > 3 { base64_value(d)? } else { 0 };
        let [_, x, y, z] = (first | third | fourth).to_be_bytes();
        out.push(x);
        if symbols > 2 {
            out.push(y);
        } else if y != 0 {
            return None;
        }
        if symbols > 3 {
            out.push(z);
        } else if z != 0 {
            return None;
        }
    }
    Some(out)
}

/// A decimal number, as Rust's `parse` reads it: there may be a plus sign before it.
pub fn parse_u32(text: &[u8]) -> Option<u32> {
    let digits = if byte(text, 0) == b'+' { rest(text, 1) } else { text };
    if digits.is_empty() {
        return None;
    }
    let mut number = 0u32;
    for &digit in digits {
        if digit < b'0' || digit > b'9' {
            return None;
        }
        number = number.checked_mul(10)?.checked_add((digit - b'0') as u32)?;
    }
    Some(number)
}

pub fn decimal(number: u32) -> String {
    let mut text = String::new();
    let mut unit = 1_000_000_000u32;
    for _ in 0..10 {
        let digit = (number / unit.max(1) % 10) as u8;
        if digit != 0 || !text.is_empty() || unit == 1 {
            text.push((b'0' + digit) as char);
        }
        unit /= 10;
    }
    text
}

/// The number here, as if zeros followed the data.
pub fn u16_le(data: &[u8], at: usize) -> u16 {
    let data = rest(data, at);
    byte(data, 0) as u16 | (byte(data, 1) as u16) << 8
}

/// The number here, as if zeros followed the data.
pub fn u16_be(data: &[u8], at: usize) -> u16 {
    let data = rest(data, at);
    (byte(data, 0) as u16) << 8 | byte(data, 1) as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_is_strict() {
        assert_eq!(base64_decode(b"aGVsbG8=").unwrap(), b"hello");
        assert_eq!(base64_decode(b"aGVsbG8h").unwrap(), b"hello!");
        assert_eq!(base64_decode(b"aGU=aGU=").unwrap(), b"hehe");
        assert_eq!(base64_decode(b"").unwrap(), b"");
        assert!(base64_decode(b"aGVsbG8").is_none());
        assert!(base64_decode(b"aGVsbG9=").is_none(), "stray bits");
        assert!(base64_decode(b"aGVs\nbG8").is_none());
        assert!(base64_decode(b"====").is_none());
    }
}
