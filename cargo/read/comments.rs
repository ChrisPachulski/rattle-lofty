// Written by twins.pl from src/read/comments.rt: change that one.
//! Blocks of Vorbis comments, which Ogg files and FLAC files have.

use crate::error::{Result, invalid};
use crate::picture::{Picture, PictureType};
use crate::read::bytes::{base64_decode, decimal, part, parse_u32, rest, same_letters, u32_le};
use crate::read::text::{latin1_decode, utf8_decode};
use crate::tag::{ItemKey, Tag, TagType};

/// Takes a length and that many bytes from the front of `data`. Gives those bytes and what comes after them.
fn counted(data: &[u8]) -> Option<(&[u8], &[u8])> {
    let len = u32_le(data, 0)? as usize;
    let data = rest(data, 4);
    if len > data.len() {
        return None;
    }
    Some((part(data, 0, len), rest(data, len)))
}

/// The key and the value of a comment, which its first equals sign parts.
fn split(comment: &[u8]) -> Option<(&[u8], &[u8])> {
    for at in 0..comment.len() {
        if comment[at] == b'=' {
            return Some((part(comment, 0, at), rest(comment, at + 1)));
        }
    }
    None
}

fn is_valid_key(key: &[u8]) -> bool {
    for &byte in key {
        if byte < b' ' || byte > b'}' {
            return false;
        }
    }
    true
}

/// The comments that are kept, in lofty's order.
struct Kept {
    items: Vec<(String, String)>,
    pictures: Vec<Picture>,
}

impl Kept {
    /// Puts an item in place of those with its key.
    fn replace(&mut self, key: &str, number: u32) {
        let mut others = Vec::new();
        for (other, value) in std::mem::take(&mut self.items) {
            if !same_letters(other.as_bytes(), key.as_bytes()) {
                others.push((other, value));
            }
        }
        others.push((String::from(key), decimal(number)));
        self.items = others;
    }

    /// Removes the items with this key. Those at the start change places with them, as they do in lofty.
    fn remove(&mut self, key: &str) {
        let mut found = 0usize;
        for at in 0..self.items.len() {
            if at < self.items.len() && same_letters(self.items[at].0.as_bytes(), key.as_bytes()) {
                if found < self.items.len() {
                    self.items.swap(found, at);
                }
                found = found.saturating_add(1);
            }
        }
        if found <= self.items.len() {
            self.items = self.items.split_off(found);
        }
    }

    /// Reads a number that may have the total after a slash.
    fn pair(&mut self, value: String, key: &str, others: [&str; 2], total_key: &str, other_total: &str) {
        let bytes = value.as_bytes();
        let mut slash = bytes.len();
        for at in 0..bytes.len() {
            if bytes[at] == b'/' {
                slash = at;
                break;
            }
        }
        if slash < bytes.len()
            && let Some(total) = parse_u32(rest(bytes, slash + 1))
        {
            self.replace(total_key, total);
            self.remove(other_total);
        }
        if let Some(number) = parse_u32(part(bytes, 0, slash)) {
            for other in others {
                self.remove(other);
            }
            self.replace(key, number);
        } else {
            self.items.push((String::from(key), value));
        }
    }
}

/// Reads a block of comments.
pub fn read_comments(data: &[u8]) -> Result<Tag> {
    let Some((vendor, data)) = counted(data) else {
        return invalid("vendor string has a bad size");
    };
    let Some(count) = u32_le(data, 0) else {
        return invalid("failed to fill whole buffer");
    };
    // lofty counts the four bytes of the vendor's length too.
    if count as usize > (data.len() + 4) / 4 {
        return invalid("too many comments");
    }
    let mut data = rest(data, 4);
    let mut kept = Kept { items: Vec::new(), pictures: Vec::new() };
    for _ in 0..count {
        let Some((comment, after)) = counted(data) else {
            return invalid("comment has a bad size");
        };
        data = after;
        let Some((key, value)) = split(comment) else {
            continue;
        };
        if same_letters(key, b"METADATA_BLOCK_PICTURE") {
            if let Some(block) = base64_decode(value)
                && let Ok(picture) = Picture::from_flac_bytes(block.as_slice())
            {
                kept.pictures.push(picture);
            }
        } else if same_letters(key, b"COVERART") {
            // What came before METADATA_BLOCK_PICTURE: the image alone.
            if let Some(image) = base64_decode(value) {
                if image.len() < 8 {
                    return invalid("cover art is too short");
                }
                kept.pictures.push(Picture::from_image(PictureType::Other, image, "image/"));
            }
        } else if let Ok(value) = utf8_decode(value) {
            if same_letters(key, b"TRACKNUMBER") {
                kept.pair(value, "TRACKNUMBER", ["TRACKNUMBER", "TRACKNUM"], "TRACKTOTAL", "TOTALTRACKS");
            } else if same_letters(key, b"DISCNUMBER") {
                kept.pair(value, "DISCNUMBER", ["", ""], "DISCTOTAL", "TOTALDISCS");
            } else if is_valid_key(key)
                && let Ok(key) = utf8_decode(key)
            {
                kept.items.push((key, value));
            }
        }
    }

    let mut tag = Tag::new(TagType::VorbisComments);
    for (key, value) in kept.items {
        if let Some(key) = ItemKey::from_key(TagType::VorbisComments, key.as_str()) {
            tag.push_text(key, value);
        }
    }
    let vendor = match utf8_decode(vendor) {
        Ok(vendor) => vendor,
        Err(_) => latin1_decode(vendor),
    };
    if !vendor.is_empty() && !tag.has(ItemKey::EncoderSoftware) {
        tag.push_text(ItemKey::EncoderSoftware, vendor);
    }
    for picture in kept.pictures {
        tag.push_picture(picture);
    }
    Ok(tag)
}
