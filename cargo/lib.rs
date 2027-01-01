//! The tags, the pictures and the properties of audio files, with no outside dependencies: what most
//! programs use of lofty 0.25.5, under the same names.
//!
//! Programs switch with `use rattle_lofty as lofty;`. The code is ported from lofty and ogg_pager
//! (see NOTICE) and checked against them by `oracle/`.

// Written by twins.pl from src/lib.rt: change that one.

pub mod config;
pub mod error;
#[path = "../src/file.rs"]
pub mod file;
pub mod picture;
#[path = "../src/probe.rs"]
pub mod probe;
pub mod properties;
pub mod tag;

mod keys;
mod read;
#[path = "../src/util.rs"]
mod util;
#[path = "../src/write.rs"]
mod write;
#[path = "../src/write_atom.rs"]
mod write_atom;
#[path = "../src/write_block.rs"]
mod write_block;
#[path = "../src/write_picture.rs"]
mod write_picture;

pub mod prelude {
    pub use crate::file::{AudioFile, TaggedFileExt};
    pub use crate::tag::{Accessor, ItemKey, TagExt};
}

pub use crate::probe::read_from_path;
