// Written by twins.pl from src/read/mp4_properties.rt: change that one.
//! What the atoms of an MP4 file's first audio track say of its sound.

use std::time::Duration;

use crate::error::{Result, invalid};
use crate::properties::FileProperties;
use crate::read::bytes::{div_round, same, u32_be};
use crate::read::flac;
use crate::read::mp4::{Atom, Atoms};
use crate::read::stream::{Input, Memory, Source};

const SAMPLE_RATES: [u32; 15] =
    [96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350, 0, 0];

/// Where the sound of a track is described.
struct Track {
    is_audio: bool,
    time: Option<Atom>,
    info: Option<Atom>,
}

fn read_track<S: Source>(atoms: &mut Atoms<'_, S>, media: &Atom) -> Result<Track> {
    let mut track = Track { is_audio: false, time: None, info: None };
    atoms.seek(media.data_start());
    let mut read = 8u64;
    for _ in 0..media.len {
        if read >= media.len {
            break;
        }
        let Some(atom) = atoms.next()? else {
            break;
        };
        read = read.saturating_add(atom.len);
        if atom.is(b"mdhd") {
            atoms.skip_rest(&atom)?;
            track.time = Some(atom);
        } else if atom.is(b"hdlr") && atom.len >= 20 {
            atoms.skip(8);
            if same(atoms.four()?.as_slice(), b"soun") {
                track.is_audio = true;
            }
            atoms.skip_atom(atom.extended, atom.len - 12)?;
        } else if atom.is(b"minf") {
            // lofty looks for more atoms in this one.
            track.info = Some(atom);
        } else {
            atoms.skip_rest(&atom)?;
        }
    }
    Ok(track)
}

/// The time scale and the duration in it.
fn read_time<S: Source>(atoms: &mut Atoms<'_, S>) -> Result<(u32, u64)> {
    let version = atoms.u8()?;
    atoms.u24()?;
    if version == 1 {
        atoms.u64()?;
        atoms.u64()?;
        return Ok((atoms.u32()?, atoms.u64()?));
    }
    atoms.u32()?;
    atoms.u32()?;
    Ok((atoms.u32()?, atoms.u32()? as u64))
}

/// Whether a table of sample durations has anything but one entry with a duration of 1.
fn read_sample_durations<S: Source>(atoms: &mut Atoms<'_, S>) -> Result<bool> {
    let head = atoms.read(8)?;
    let count = u32_be(head.as_slice(), 4).unwrap_or(0);
    if count > 16 * 1024 * 1024 {
        return invalid("attempted allocation would exceed global limits");
    }
    let mut is_one = false;
    for _ in 0..count {
        atoms.four()?;
        is_one = u32::from_be_bytes(atoms.four()?) == 1;
    }
    Ok(!(count == 1 && is_one))
}

/// The sample description, and whether there is a table of sample durations that says something.
fn read_info<S: Source>(atoms: &mut Atoms<'_, S>, len: u64) -> Result<Option<(Vec<u8>, bool)>> {
    let Some(table) = atoms.find(b"stbl", len)? else {
        return Ok(None);
    };
    let mut description = None;
    let mut has_durations = false;
    let mut read = 0u64;
    for _ in 0..table.data_len() {
        if read >= table.data_len() {
            break;
        }
        let Some(atom) = atoms.next()? else {
            break;
        };
        read = read.saturating_add(atom.len);
        if atom.is(b"stsd") {
            description = Some(atoms.read(atom.data_len())?);
        } else if atom.is(b"stts") {
            has_durations = read_sample_durations(atoms)?;
        } else if !atom.is(b"----") {
            atoms.skip_rest(&atom)?;
        }
    }
    Ok(match description {
        Some(description) => Some((description, has_durations)),
        None => None,
    })
}

/// Reads the head of a descriptor and gives its tag.
fn read_descriptor<S: Source>(atoms: &mut Atoms<'_, S>) -> Result<u8> {
    let tag = atoms.u8()?;
    for _ in 0..4 {
        if atoms.u8()? & 0x80 == 0 {
            break;
        }
    }
    Ok(tag)
}

/// Reads what the decoder is told: the sample rate and the channels, which are better than those before it.
fn read_decoder_info<S: Source>(atoms: &mut Atoms<'_, S>, properties: &mut FileProperties) -> Result<()> {
    let first = atoms.u8()?;
    let second = atoms.u8()?;
    let mut object = first >> 3;
    let mut index = (first & 7) << 1 | second >> 7;
    let mut channels = second >> 3 & 15;
    let is_extended = object == 31;
    if is_extended {
        object = 32 + (first & 7 | second >> 5);
        index = second >> 1 & 15;
    }
    if object == 0 || object == 10 || object == 11 || object == 18 {
        return invalid("invalid audio object type");
    }
    if index == 15 {
        let explicit = atoms.u24()?;
        let sample_rate = if is_extended {
            channels = (explicit >> 4 & 15) as u8;
            explicit >> 1
        } else {
            channels = atoms.u8()? >> 1 & 15;
            explicit << 1
        };
        if sample_rate > 0 {
            properties.sample_rate = Some(sample_rate);
        }
    } else if index < 15 {
        properties.sample_rate = Some(SAMPLE_RATES[index as usize]);
        if is_extended {
            channels = second & 1 | atoms.u8()? & 0xe0;
        }
    }
    if channels > 0 {
        properties.channels = Some(channels);
    }
    if object == 36 && same(atoms.read(5)?.as_slice(), b"\0ALS\0") {
        properties.sample_rate = Some(atoms.u32()?);
        atoms.skip(4);
        properties.channels = Some((atoms.u16()? as u8).wrapping_add(1));
    }
    Ok(())
}

fn read_aac<S: Source>(atoms: &mut Atoms<'_, S>, properties: &mut FileProperties, millis: u64) -> Result<()> {
    let Ok(Some(atom)) = atoms.next() else {
        return Ok(());
    };
    if !atom.is(b"esds") || atoms.u32()? != 0 || read_descriptor(atoms)? != 3 {
        return Ok(());
    }
    atoms.skip(3);
    if read_descriptor(atoms)? != 4 {
        return Ok(());
    }
    atoms.u8()?;
    atoms.skip(8);
    let bitrate = atoms.u32()?;
    if read_descriptor(atoms)? == 5 {
        read_decoder_info(atoms, properties)?;
    }
    if bitrate > 0 || millis == 0 {
        properties.audio_bitrate = Some(bitrate / 1000);
    }
    Ok(())
}

fn read_alac<S: Source>(atoms: &mut Atoms<'_, S>, properties: &mut FileProperties) -> Result<()> {
    if atoms.len() != 80 {
        return Ok(());
    }
    let Ok(Some(atom)) = atoms.next() else {
        return Ok(());
    };
    if !atom.is(b"alac") {
        return Ok(());
    }
    atoms.skip(9);
    properties.bit_depth = Some(atoms.u8()?);
    atoms.skip(3);
    properties.channels = Some(atoms.u8()?);
    atoms.skip(6);
    properties.audio_bitrate = Some(atoms.u32()? / 1000);
    properties.sample_rate = Some(atoms.u32()?);
    Ok(())
}

fn read_flac<S: Source>(atoms: &mut Atoms<'_, S>, properties: &mut FileProperties) -> Result<()> {
    let Some(atom) = atoms.next()? else {
        return Ok(());
    };
    if !atom.is(b"dfLa") {
        return Ok(());
    }
    atoms.skip(4);
    if atom.len.wrapping_sub(12) < 18 {
        return Ok(());
    }
    let size = u32::from_be_bytes(atoms.four()?) & 0xff_ffff;
    let info = atoms.read(size as u64)?;
    let Some(read) = flac::read_properties(info.as_slice(), 0, 0) else {
        return invalid("failed to fill whole buffer");
    };
    properties.sample_rate = read.sample_rate;
    properties.bit_depth = read.bit_depth;
    properties.channels = read.channels;
    Ok(())
}

/// Reads sample descriptions up to the first that is known.
fn read_description(description: &[u8], properties: &mut FileProperties, millis: u64) -> Result<()> {
    let len = description.len() as u64;
    let mut input = Input::new(Memory { data: description }, len);
    let mut atoms = Atoms::new(&mut input);
    atoms.skip(4);
    for _ in 0..atoms.u32()? {
        let Some(atom) = atoms.next()? else {
            return invalid("expected sample entry atom");
        };
        if atom.extended || atom.is(b"----") {
            return invalid("unexpected sample entry atom");
        }
        atoms.skip(8);
        let version = atoms.u16()?;
        if version > 2 {
            return invalid("unsupported sample entry version");
        }
        atoms.skip(6);
        properties.channels = Some(atoms.u16()? as u8);
        atoms.skip(6);
        properties.sample_rate = Some(atoms.u32()? >> 16);
        if version == 1 {
            atoms.skip(16);
        } else if version == 2 {
            let size = atoms.u32()?;
            atoms.skip(32 + size as u64);
        }
        if atom.is(b"mp4a") {
            return read_aac(&mut atoms, properties, millis);
        }
        if atom.is(b"alac") {
            return read_alac(&mut atoms, properties);
        }
        if atom.is(b"fLaC") {
            return read_flac(&mut atoms, properties);
        }
        // lofty goes this much further, and not to the end of the entry.
        let read = atoms.position().saturating_sub(atom.start);
        atoms.skip_atom(false, read)?;
    }
    Ok(())
}

fn find_media_len<S: Source>(atoms: &mut Atoms<'_, S>) -> Result<Option<u64>> {
    atoms.seek(0);
    for _ in 0..atoms.len() {
        let Ok(Some(atom)) = atoms.next() else {
            break;
        };
        if atom.is(b"mdat") {
            return Ok(Some(atom.data_len()));
        }
        // Where this fails, lofty takes it that there are no media data.
        if atoms.skip_rest(&atom).is_err() {
            break;
        }
    }
    Ok(None)
}

pub fn read_properties<S: Source>(
    atoms: &mut Atoms<'_, S>,
    tracks: &[Atom],
    file: u64,
) -> Result<FileProperties> {
    let mut found = Track { is_audio: false, time: None, info: None };
    for media in tracks {
        if !found.is_audio {
            found = read_track(atoms, media)?;
        }
    }
    if !found.is_audio {
        return invalid("file contains no audio tracks");
    }
    let Some(time) = found.time else {
        return invalid("audio track has no \"mdhd\" atom");
    };
    atoms.seek(time.data_start());
    let (scale, duration) = read_time(atoms)?;
    let mut properties = FileProperties::unknown();
    let mut millis = 0;
    if scale > 0 {
        millis = div_round(duration.wrapping_mul(1000), scale as u64);
        properties.duration = Duration::from_millis(millis);
    }
    let Some(info) = found.info else {
        return Ok(properties);
    };
    atoms.seek(info.data_start());
    let Some((description, has_durations)) = read_info(atoms, info.data_len())? else {
        return Ok(properties);
    };
    read_description(description.as_slice(), &mut properties, millis)?;
    if duration == 0 {
        return Ok(properties);
    }
    let Some(media) = find_media_len(atoms)? else {
        return Ok(properties);
    };
    if has_durations {
        let bits = (media as u128 * 8 * scale as u128).checked_div(duration as u128).unwrap_or(0);
        properties.audio_bitrate = Some(bits as u32 / 1000);
    }
    if millis == 0 {
        return Ok(properties);
    }
    properties.overall_bitrate = Some(file.wrapping_mul(8).checked_div(millis).unwrap_or(0) as u32);
    if properties.audio_bitrate.unwrap_or(0) == 0 {
        properties.audio_bitrate = Some(media.wrapping_mul(8).checked_div(millis).unwrap_or(0) as u32);
    }
    Ok(properties)
}
