// Written by twins.pl from src/read/mp4.rt: change that one.
//! MP4 atoms, and the items of `moov.udta.meta.ilst`.

use crate::config::ParseOptions;
use crate::error::{Result, invalid};
use crate::picture::{MimeType, Picture, PictureType};
use crate::properties::FileProperties;
use crate::read::bytes::{byte, decimal, same, u16_be, u32_be};
use crate::read::genres::genre;
use crate::read::mp4_properties::read_properties;
use crate::read::stream::{Input, Memory, Source, read_four, read_u8, read_u16_be, read_u32_be, read_vec};
use crate::read::text::{utf8_decode, utf8_from, utf16_decode};
use crate::tag::{ItemKey, Tag, TagType};

/// The header of an atom.
pub struct Atom {
    pub start: u64,
    /// With the header.
    pub len: u64,
    pub extended: bool,
    /// `----` if the atom is a freeform one, whose names come next.
    pub name: [u8; 4],
    pub mean: String,
    pub free_name: String,
}

impl Atom {
    pub fn header_len(&self) -> u64 {
        if self.extended { 16 } else { 8 }
    }

    pub fn data_start(&self) -> u64 {
        self.start.saturating_add(self.header_len())
    }

    pub fn data_len(&self) -> u64 {
        self.len.saturating_sub(self.header_len())
    }

    pub fn is(&self, name: &[u8]) -> bool {
        same(self.name.as_slice(), name)
    }

    fn is_same(&self, other: &Atom) -> bool {
        self.is(other.name.as_slice())
            && same(self.mean.as_bytes(), other.mean.as_bytes())
            && same(self.free_name.as_bytes(), other.free_name.as_bytes())
    }
}

/// An input that keeps count of what is left of the atom it is in.
///
/// Its arithmetic is lofty's, whose results decide what is read of a file with wrong sizes.
pub struct Atoms<'a, S: Source> {
    input: &'a mut Input<S>,
    start: u64,
    left: u64,
    len: u64,
}

impl<'a, S: Source> Atoms<'a, S> {
    pub fn new(input: &'a mut Input<S>) -> Atoms<'a, S> {
        let len = input.len();
        Atoms { input, start: 0, left: len, len }
    }

    /// Takes these bytes of the file for all there is.
    pub fn set_bounds(&mut self, start: u64, len: u64) {
        self.start = start;
        self.left = len;
        self.len = len;
    }

    pub fn len(&self) -> u64 {
        self.len
    }

    pub fn position(&self) -> u64 {
        self.input.position()
    }

    pub fn skip(&mut self, count: u64) {
        self.left = self.left.saturating_sub(count);
        self.input.skip(count);
    }

    fn back(&mut self, count: u64) {
        self.left = self.left.saturating_add(count);
        self.input.back(count);
    }

    pub fn seek(&mut self, at: u64) {
        if at > self.len {
            self.seek_to_end();
            return;
        }
        let at = self.start.saturating_add(at);
        self.input.seek(at);
        self.left = self.len.saturating_sub(at);
    }

    fn seek_to_end(&mut self) {
        self.left = 0;
        self.input.seek(self.start.saturating_add(self.len));
    }

    /// Reads bytes of the atom. This goes past its end if it does not start there.
    pub fn read(&mut self, count: u64) -> Result<Vec<u8>> {
        if count > 0 && self.left == 0 {
            return invalid("failed to fill whole buffer");
        }
        if count > 1 << 32 {
            return invalid("attempted allocation would exceed global limits");
        }
        let out = read_vec(self.input, count as usize)?;
        self.left = self.left.saturating_sub(count);
        Ok(out)
    }

    /// Reads a number wherever that is.
    pub fn u8(&mut self) -> Result<u8> {
        self.left = self.left.saturating_sub(1);
        read_u8(self.input)
    }

    pub fn u16(&mut self) -> Result<u16> {
        self.left = self.left.saturating_sub(2);
        read_u16_be(self.input)
    }

    pub fn u24(&mut self) -> Result<u32> {
        let high = self.u8()? as u32;
        Ok(high << 16 | self.u16()? as u32)
    }

    pub fn u32(&mut self) -> Result<u32> {
        self.left = self.left.saturating_sub(4);
        read_u32_be(self.input)
    }

    pub fn u64(&mut self) -> Result<u64> {
        let high = self.u32()? as u64;
        Ok(high << 32 | self.u32()? as u64)
    }

    /// Reads four bytes of the atom.
    pub fn four(&mut self) -> Result<[u8; 4]> {
        if self.left == 0 {
            return invalid("failed to fill whole buffer");
        }
        let out = read_four(self.input)?;
        self.left = self.left.saturating_sub(4);
        Ok(out)
    }

    /// Reads the next header. `None` means that nothing after this can be read.
    pub fn next(&mut self) -> Result<Option<Atom>> {
        if self.left == 0 {
            return Ok(None);
        }
        if self.left < 8 {
            return invalid("atom has a bad size");
        }
        let left = self.left;
        self.next_of(left)
    }

    /// The same, if there are `left` bytes to read.
    pub fn next_of(&mut self, left: u64) -> Result<Option<Atom>> {
        let Some(mut atom) = self.read_header(left)? else {
            return Ok(None);
        };
        if atom.is(b"----") {
            // Wrapping, as lofty's release build does when a long header is all that is left.
            let mut left_in = atom.len.saturating_sub(8);
            if left.wrapping_sub(atom.header_len()) < 8 || left_in < 24 {
                return invalid("freeform atom is too small");
            }
            atom.mean = self.read_free_name(b"mean", &mut left_in)?;
            atom.free_name = self.read_free_name(b"name", &mut left_in)?;
        }
        Ok(Some(atom))
    }

    fn read_header(&mut self, left: u64) -> Result<Option<Atom>> {
        let start = self.position();
        let mut len = u32::from_be_bytes(self.four()?) as u64;
        let name = self.four()?;
        for byte in name {
            if (byte < 0x20 || byte > 0x7e) && byte != 0xa9 {
                self.seek_to_end();
                return Ok(None);
            }
        }
        let mut extended = false;
        if len == 0 {
            // To the end of the atom around it. lofty does not count the header here.
            len = self.start.saturating_add(self.len).wrapping_sub(self.position());
            let at = self.position();
            self.seek(at);
        } else if len == 1 {
            let size = self.read(8)?;
            let size = size.as_slice();
            len = (u32_be(size, 0).unwrap_or(0) as u64) << 32 | u32_be(size, 4).unwrap_or(0) as u64;
            extended = true;
        }
        let atom = Atom { start, len, extended, name, mean: String::new(), free_name: String::new() };
        if len < atom.header_len() {
            return invalid("atom is too small");
        }
        if atom.data_len() > left {
            if atom.is(b"free") {
                self.seek_to_end();
                return Ok(None);
            }
            return invalid("atom has a bad size");
        }
        Ok(Some(atom))
    }

    fn read_free_name(&mut self, name: &[u8], left: &mut u64) -> Result<String> {
        let Some(atom) = self.read_header(*left)? else {
            return invalid("freeform atom has no name");
        };
        if !atom.is(name) || atom.len < 12 || atom.len > *left {
            return invalid("freeform atom has a bad name");
        }
        self.skip(4);
        let content = self.read(atom.len - 12)?;
        *left = left.saturating_sub(atom.len);
        utf8_decode(content.as_slice())
    }

    /// Goes from the end of a header to the end of an atom of this length.
    pub fn skip_atom(&mut self, extended: bool, len: u64) -> Result<()> {
        if !extended {
            // lofty's own truncation; only an atom of more than 4 GiB that says it is 0 long has it.
            let len = len as u32;
            if len >= 8 {
                self.skip(len as u64 - 8);
            } else {
                self.back(8 - len as u64);
            }
            return Ok(());
        }
        let Some(end) = self.position().checked_add(len.saturating_sub(16)) else {
            return invalid("atom is too large");
        };
        self.seek(end);
        Ok(())
    }

    pub fn skip_rest(&mut self, atom: &Atom) -> Result<()> {
        self.skip_atom(atom.extended, atom.len)
    }

    /// Finds an atom among those in the next `left` bytes.
    pub fn find(&mut self, name: &[u8], left: u64) -> Result<Option<Atom>> {
        let mut left = left;
        // Each atom has eight bytes or more.
        for _ in 0..left {
            if left < 8 {
                break;
            }
            let Some(atom) = self.next_of(left)? else {
                break;
            };
            if atom.is(name) {
                return Ok(Some(atom));
            }
            self.skip_rest(&atom)?;
            left = left.saturating_sub(atom.len);
        }
        Ok(None)
    }

    /// The same, where `read` of `len` bytes are taken to be read.
    fn find_from(&mut self, name: &[u8], read: u64, len: u64) -> Result<Option<Atom>> {
        let mut read = read;
        for _ in 0..len {
            if read >= len {
                break;
            }
            let Some(atom) = self.next()? else {
                break;
            };
            if atom.is(name) {
                return Ok(Some(atom));
            }
            read = read.saturating_add(atom.len);
            self.skip_rest(&atom)?;
        }
        Ok(None)
    }
}

/// The value of a `data` atom.
enum Value {
    Text(String),
    Flag(bool),
    Picture(Picture),
    /// Bytes without a type, such as track numbers.
    Untyped(Vec<u8>),
    Signed(i32),
    Unsigned,
    Other(Vec<u8>),
}

struct Item {
    atom: Atom,
    values: Vec<Value>,
}

/// Adds the values to those of the item with the same name, or as a new item.
fn merge(items: &mut Vec<Item>, item: Item) {
    let mut found = items.len();
    for at in 0..items.len() {
        if items[at].atom.is_same(&item.atom) {
            found = at;
            break;
        }
    }
    if found < items.len() {
        for value in item.values {
            if found < items.len() {
                items[found].values.push(value);
            }
        }
    } else {
        items.push(item);
    }
}

/// The types and contents of the `data` atoms in an atom.
fn read_data<S: Source>(atoms: &mut Atoms<'_, S>, atom: &Atom) -> Result<Vec<(u32, Vec<u8>)>> {
    let mut out = Vec::new();
    let end = atom.start.saturating_add(atom.len);
    let at = atoms.position();
    if end < at {
        return invalid("atom has a bad size");
    }
    let to_read = end - at;
    let mut read = 0u64;
    for _ in 0..to_read {
        if read >= to_read {
            break;
        }
        let Some(next) = atoms.next()? else {
            break;
        };
        if next.len < 16 {
            break;
        }
        if !next.is(b"data") {
            read = read.saturating_add(next.len);
            atoms.skip_rest(&next)?;
            continue;
        }
        if atoms.u8()? != 0 {
            atoms.skip(next.len - 9);
            read = read.saturating_add(next.len - 9);
            continue;
        }
        let kind = atoms.u24()?;
        // The locale.
        atoms.skip(4);
        if next.len > 16 {
            out.push((kind, atoms.read(next.len - 16)?));
        }
        read = read.saturating_add(next.len);
    }
    Ok(out)
}

fn picture_of(kind: u32, data: Vec<u8>) -> Option<Picture> {
    let mime_type = match kind {
        0 => None,
        12 => Some(MimeType::Gif),
        13 => Some(MimeType::Jpeg),
        14 => Some(MimeType::Png),
        27 => Some(MimeType::Bmp),
        _ => return None,
    };
    Some(Picture { pic_type: PictureType::Other, mime_type, description: None, data })
}

fn signed(data: &[u8]) -> Result<i32> {
    let (a, b) = (byte(data, 0), byte(data, 1));
    match data.len() {
        1 => Ok(a as i32),
        2 => Ok(u16_be(data, 0) as i16 as i32),
        3 => Ok(i32::from_be_bytes([if a & 0x80 != 0 { 0xff } else { 0 }, a, b, byte(data, 2)])),
        4 => Ok(i32::from_be_bytes([a, b, byte(data, 2), byte(data, 3)])),
        _ => invalid("unexpected atom size for an integer"),
    }
}

/// Turns what was read into values. An error means that lofty drops the atom.
fn values_of(data: Vec<(u32, Vec<u8>)>, is_cover: bool) -> Result<Vec<Value>> {
    let mut values = Vec::new();
    for (kind, data) in data {
        if is_cover {
            match picture_of(kind, data) {
                Some(picture) => values.push(Value::Picture(picture)),
                None => return invalid("picture has an unknown type"),
            }
            continue;
        }
        values.push(match kind {
            0 => Value::Untyped(data),
            1 => Value::Text(utf8_from(data)?),
            2 => Value::Text(utf16_decode(data.as_slice(), true)?),
            21 => Value::Signed(signed(data.as_slice())?),
            22 => {
                signed(data.as_slice())?;
                Value::Unsigned
            }
            _ => Value::Other(data),
        });
    }
    Ok(values)
}

fn read_ilst(content: &[u8]) -> Result<Vec<Item>> {
    let len = content.len() as u64;
    let mut input = Input::new(Memory { data: content }, len);
    let mut atoms = Atoms::new(&mut input);
    let mut items: Vec<Item> = Vec::new();
    let mut genres: Option<Item> = None;
    let mut has_genre = false;
    // Each atom has eight bytes or more.
    for _ in 0..len {
        let Ok(Some(atom)) = atoms.next() else {
            break;
        };
        if atom.is(b"free") || atom.is(b"skip") {
            atoms.skip_rest(&atom)?;
            continue;
        }
        let data = read_data(&mut atoms, &atom)?;
        let Some((_, first)) = data.first() else {
            continue;
        };
        if atom.is(b"gnre") {
            // Genres by number, which count only if none has a name.
            let mut values = Vec::new();
            for (_, data) in &data {
                if data.len() >= 2
                    && let Some(name) = genre((data[1] as usize).wrapping_sub(1))
                {
                    values.push(Value::Text(String::from(name)));
                }
            }
            let mut item = genres.take().unwrap_or(Item { atom: Atom { name: *b"\xa9gen", ..atom }, values: Vec::new() });
            item.values.append(&mut values);
            genres = Some(item);
            continue;
        }
        if atom.is(b"plID") {
            continue;
        }
        let is_flag =
            atom.is(b"cpil") || atom.is(b"hdvd") || atom.is(b"pcst") || atom.is(b"pgap") || atom.is(b"shwm");
        let mut values = Vec::new();
        if is_flag {
            let mut is_set = false;
            for &byte in first {
                is_set |= byte != 0;
            }
            values.push(Value::Flag(is_set));
        } else {
            match values_of(data, atom.is(b"covr")) {
                Ok(read) => values = read,
                Err(_) => continue,
            }
        }
        has_genre |= atom.is(b"\xa9gen");
        items.push(Item { atom, values });
    }
    if let Some(item) = genres
        && !has_genre
        && !item.values.is_empty()
    {
        items.push(item);
    }
    Ok(items)
}

/// What `keys.rt` calls an atom.
fn key_of(atom: &Atom) -> Option<ItemKey> {
    if atom.is(b"----") {
        let mut name = String::from("----:");
        name.push_str(atom.mean.as_str());
        name.push(':');
        name.push_str(atom.free_name.as_str());
        return ItemKey::from_key(TagType::Mp4Ilst, name.as_str());
    }
    // The only letter of a name that is not ASCII is the copyright sign, mostly the first.
    let [a, b, c, d] = atom.name;
    if a == 0xa9 && b < 0x80 && c < 0x80 && d < 0x80 {
        let name = [0xc2, a, b, c, d];
        return match std::str::from_utf8(name.as_slice()) {
            Ok(name) => ItemKey::from_key(TagType::Mp4Ilst, name),
            Err(_) => None,
        };
    }
    match std::str::from_utf8(atom.name.as_slice()) {
        Ok(name) => ItemKey::from_key(TagType::Mp4Ilst, name),
        Err(_) => None,
    }
}

fn advisory(value: &Value) -> Option<u32> {
    let number = match value {
        Value::Signed(number) => *number,
        Value::Untyped(data) | Value::Other(data) => byte(data.as_slice(), 0) as i32,
        _ => return None,
    };
    match number {
        0 => Some(0),
        1 | 4 => Some(1),
        2 => Some(2),
        _ => None,
    }
}

/// Adds an item. True if lofty keeps some of its values to itself.
fn add_item(tag: &mut Tag, atom: &Atom, values: Vec<Value>) -> bool {
    let key = key_of(atom);
    let mut keeps = false;
    for value in values {
        match (value, key) {
            (Value::Text(text), Some(key)) => {
                if key as u8 != ItemKey::Popularimeter as u8 {
                    tag.push_text(key, text);
                }
            }
            (Value::Flag(is_set), Some(key)) => {
                tag.push_text(key, String::from(if is_set { "1" } else { "0" }));
            }
            (Value::Picture(picture), None) => tag.push_picture(picture),
            (Value::Untyped(data), Some(_)) if data.len() >= 6 && (atom.is(b"trkn") || atom.is(b"disk")) => {
                let (number, total) = if atom.is(b"trkn") {
                    (ItemKey::TrackNumber, ItemKey::TrackTotal)
                } else {
                    (ItemKey::DiscNumber, ItemKey::DiscTotal)
                };
                let data = data.as_slice();
                if u16_be(data, 2) > 0 {
                    tag.set_text(number, decimal(u16_be(data, 2) as u32));
                }
                if u16_be(data, 4) > 0 {
                    tag.set_text(total, decimal(u16_be(data, 4) as u32));
                }
            }
            _ => keeps = true,
        }
    }
    keeps
}

fn into_tag(items: Vec<Item>) -> Tag {
    let mut tag = Tag::new(TagType::Mp4Ilst);
    let mut rating = None;
    let mut has_rating = false;
    for item in items {
        let mut number = None;
        if atom_is_rating(&item.atom) {
            for value in &item.values {
                if number.is_none() {
                    number = advisory(value);
                }
            }
        }
        let keeps = add_item(&mut tag, &item.atom, item.values);
        if keeps && !has_rating && atom_is_rating(&item.atom) {
            has_rating = true;
            rating = number;
        }
    }
    if let Some(rating) = rating {
        tag.set_text(ItemKey::ParentalAdvisory, decimal(rating));
    }
    tag
}

fn atom_is_rating(atom: &Atom) -> bool {
    atom.is(b"rtng")
}

/// Whether a `meta` atom has a version and flags. Goes past them.
fn meta_is_full<S: Source>(atoms: &mut Atoms<'_, S>) -> Result<bool> {
    atoms.four()?;
    let name = atoms.four()?;
    for known in ["hdlr", "ilst", "mhdr", "ctry", "lang"] {
        if same(name.as_slice(), known.as_bytes()) {
            atoms.back(8);
            return Ok(false);
        }
    }
    atoms.back(4);
    Ok(true)
}

fn read_udta<S: Source>(atoms: &mut Atoms<'_, S>, len: u64) -> Result<Option<Vec<Item>>> {
    let Some(meta) = atoms.find_from(b"meta", 8, len)? else {
        return Ok(None);
    };
    let read = if meta_is_full(atoms)? { 12 } else { 8 };
    let Some(ilst) = atoms.find_from(b"ilst", read, meta.len)? else {
        return Ok(None);
    };
    let content = atoms.read(ilst.data_len())?;
    Ok(Some(read_ilst(content.as_slice())?))
}

fn check_file_type<S: Source>(atoms: &mut Atoms<'_, S>) -> Result<()> {
    let Some(atom) = atoms.next()? else {
        return invalid("unknown file type");
    };
    if !atom.is(b"ftyp") || atom.len < 12 {
        return invalid("unknown file type");
    }
    let brand = atoms.four()?;
    atoms.skip(atom.len - 12);
    utf8_decode(brand.as_slice())?;
    Ok(())
}

fn find_moov<S: Source>(atoms: &mut Atoms<'_, S>) -> Result<Atom> {
    for _ in 0..atoms.len() {
        let Ok(Some(atom)) = atoms.next() else {
            break;
        };
        if atom.is(b"moov") {
            return Ok(atom);
        }
        atoms.skip_rest(&atom)?;
    }
    invalid("file has no moov atom")
}

pub fn read<S: Source>(input: &mut Input<S>, options: ParseOptions) -> Result<(Vec<Tag>, FileProperties)> {
    let file = input.len();
    let mut atoms = Atoms::new(input);
    check_file_type(&mut atoms)?;
    let moov = find_moov(&mut atoms)?;
    atoms.set_bounds(moov.data_start(), moov.data_len());

    let mut found: Option<Vec<Item>> = None;
    let mut tracks = Vec::new();
    for _ in 0..file {
        let Ok(Some(atom)) = atoms.next() else {
            break;
        };
        if atom.is(b"trak") && options.read_properties {
            if let Some(media) = atoms.find(b"mdia", atom.data_len())? {
                atoms.skip_rest(&media)?;
                tracks.push(media);
            }
        } else if atom.is(b"udta") {
            if let Some(items) = read_udta(&mut atoms, atom.data_len())? {
                match &mut found {
                    None => found = Some(items),
                    Some(first) => {
                        for item in items {
                            merge(first, item);
                        }
                    }
                }
            }
        } else {
            atoms.skip_rest(&atom)?;
        }
    }
    let mut properties = FileProperties::unknown();
    if options.read_properties {
        atoms.set_bounds(0, file);
        properties = read_properties(&mut atoms, tracks.as_slice(), file)?;
    }
    let mut tags = Vec::new();
    if let Some(items) = found {
        tags.push(into_tag(items));
    }
    Ok((tags, properties))
}
