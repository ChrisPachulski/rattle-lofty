// Written by twins.pl from src/tag.rt: change that one.
//! The tag of any format: its items and its pictures.

use std::borrow::Cow;

pub use crate::keys::ItemKey;
use crate::picture::Picture;
pub use crate::read::time::Timestamp;
pub use crate::write::TagExt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TagType {
    Ape,
    Id3v1,
    Id3v2,
    Mp4Ilst,
    VorbisComments,
    RiffInfo,
    AiffText,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ItemValue {
    Text(String),
    /// Where something else is, such as a URL. Only ID3v2 and APE tags tell these from text.
    Locator(String),
    Binary(Vec<u8>),
}

impl ItemValue {
    pub fn text(&self) -> Option<&str> {
        match self {
            ItemValue::Text(text) => Some(text.as_str()),
            _ => None,
        }
    }

    pub fn locator(&self) -> Option<&str> {
        match self {
            ItemValue::Locator(text) => Some(text.as_str()),
            _ => None,
        }
    }

    pub fn binary(&self) -> Option<&[u8]> {
        match self {
            ItemValue::Binary(data) => Some(data.as_slice()),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TagItem {
    pub(crate) key: ItemKey,
    pub(crate) value: ItemValue,
    /// Three letters, as in ID3v2's comments; `XXX` if there is no language.
    pub(crate) lang: [u8; 3],
    pub(crate) description: String,
}

impl TagItem {
    pub fn new(key: ItemKey, value: ItemValue) -> TagItem {
        TagItem { key, value, lang: [88, 88, 88], description: String::new() }
    }

    pub fn key(&self) -> ItemKey {
        self.key
    }

    pub fn value(&self) -> &ItemValue {
        &self.value
    }

    pub fn lang(&self) -> &[u8; 3] {
        &self.lang
    }

    pub fn description(&self) -> &str {
        self.description.as_str()
    }
}

/// A tag, with its items in the order in which lofty has them.
#[derive(Debug, Clone)]
pub struct Tag {
    tag_type: TagType,
    items: Vec<TagItem>,
    pictures: Vec<Picture>,
}

impl Tag {
    pub fn new(tag_type: TagType) -> Tag {
        Tag { tag_type, items: Vec::new(), pictures: Vec::new() }
    }

    pub fn tag_type(&self) -> TagType {
        self.tag_type
    }

    pub fn items(&self) -> &[TagItem] {
        self.items.as_slice()
    }

    /// Adds an item, whether or not there is one with its key.
    pub(crate) fn push_item(&mut self, item: TagItem) {
        self.items.push(item);
    }

    pub(crate) fn push_text(&mut self, key: ItemKey, text: String) {
        self.items.push(TagItem::new(key, ItemValue::Text(text)));
    }

    pub(crate) fn push_locator(&mut self, key: ItemKey, text: String) {
        self.items.push(TagItem::new(key, ItemValue::Locator(text)));
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Adds a text in place of all items with this key.
    pub(crate) fn set_text(&mut self, key: ItemKey, text: String) {
        if !self.has(key) {
            self.push_text(key, text);
            return;
        }
        let mut others = Vec::new();
        for item in std::mem::take(&mut self.items) {
            if item.key as u8 != key as u8 {
                others.push(item);
            }
        }
        self.items = others;
        self.push_text(key, text);
    }

    pub(crate) fn has(&self, key: ItemKey) -> bool {
        for item in &self.items {
            if item.key as u8 == key as u8 {
                return true;
            }
        }
        false
    }

    /// The first item with this key.
    pub fn get(&self, key: ItemKey) -> Option<&TagItem> {
        for item in &self.items {
            if item.key as u8 == key as u8 {
                return Some(item);
            }
        }
        None
    }

    /// The first item with this key, if it is text.
    pub fn get_string(&self, key: ItemKey) -> Option<&str> {
        match &self.get(key)?.value {
            ItemValue::Text(text) => Some(text.as_str()),
            ItemValue::Locator(_) | ItemValue::Binary(_) => None,
        }
    }

    pub fn pictures(&self) -> &[Picture] {
        self.pictures.as_slice()
    }

    pub fn push_picture(&mut self, picture: Picture) {
        self.pictures.push(picture);
    }

    fn number(&self, key: ItemKey) -> Option<u32> {
        self.get_string(key)?.parse::<u32>().ok()
    }

    fn text(&self, key: ItemKey) -> Option<Cow<'_, str>> {
        match &self.get(key)?.value {
            ItemValue::Text(text) => Some(Cow::Borrowed(text.as_str())),
            _ => None,
        }
    }
}

/// The items that most tags have.
pub trait Accessor {
    fn title(&self) -> Option<Cow<'_, str>>;
    fn artist(&self) -> Option<Cow<'_, str>>;
    fn album(&self) -> Option<Cow<'_, str>>;
    fn genre(&self) -> Option<Cow<'_, str>>;
    fn comment(&self) -> Option<Cow<'_, str>>;
    fn track(&self) -> Option<u32>;
    fn track_total(&self) -> Option<u32>;
    fn disk(&self) -> Option<u32>;
    fn disk_total(&self) -> Option<u32>;
    /// The date of the recording, or else the year.
    fn date(&self) -> Option<Timestamp>;
}

impl Accessor for Tag {
    fn title(&self) -> Option<Cow<'_, str>> {
        self.text(ItemKey::TrackTitle)
    }

    fn artist(&self) -> Option<Cow<'_, str>> {
        self.text(ItemKey::TrackArtist)
    }

    fn album(&self) -> Option<Cow<'_, str>> {
        self.text(ItemKey::AlbumTitle)
    }

    fn genre(&self) -> Option<Cow<'_, str>> {
        self.text(ItemKey::Genre)
    }

    fn comment(&self) -> Option<Cow<'_, str>> {
        self.text(ItemKey::Comment)
    }

    fn track(&self) -> Option<u32> {
        self.number(ItemKey::TrackNumber)
    }

    fn track_total(&self) -> Option<u32> {
        self.number(ItemKey::TrackTotal)
    }

    fn disk(&self) -> Option<u32> {
        self.number(ItemKey::DiscNumber)
    }

    fn disk_total(&self) -> Option<u32> {
        self.number(ItemKey::DiscTotal)
    }

    fn date(&self) -> Option<Timestamp> {
        let text = match self.get_string(ItemKey::RecordingDate) {
            Some(text) => text,
            None => self.get_string(ItemKey::Year)?,
        };
        match Timestamp::parse(text.as_bytes()) {
            Ok(time) => time,
            Err(_) => None,
        }
    }
}
