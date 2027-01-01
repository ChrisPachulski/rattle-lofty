//! The pictures in the tags of audio files, with no outside dependencies: the part of lofty 0.25.5
//! that finds and writes them, under the same names.
//!
//! Programs switch with `use rattle_lofty as lofty;`. The code is ported from lofty and ogg_pager
//! (see NOTICE) and checked against them by `oracle/`. It reads every format that lofty
//! does and accepts and refuses the same files, but keeps only the pictures: a [`tag::Tag`] has no
//! items, and audio properties are not read. It writes pictures to MP3, AAC, FLAC and MP4 files.

pub mod config;
pub mod error;
pub mod file;
pub mod picture;
pub mod probe;
pub mod tag;

mod ape;
mod flac;
mod id3;
mod iff;
mod mp4;
mod mpeg;
mod ogg;
mod text;
mod timestamp;
mod util;
mod write;

pub mod prelude {
    pub use crate::file::TaggedFileExt;
    pub use crate::tag::TagExt;
}

pub use crate::probe::read_from_path;
