//! FLAC metadata blocks, for writing.

use std::io::Read;

use crate::error::Result;
use crate::util::{read_u8, read_u24_be, read_vec};

pub(crate) const STREAMINFO: u8 = 0;
pub(crate) const PADDING: u8 = 1;
pub(crate) const VORBIS_COMMENT: u8 = 4;
pub(crate) const PICTURE: u8 = 6;

pub(crate) struct Block {
    pub(crate) kind: u8,
    pub(crate) last: bool,
    /// Without the block's header.
    size: u32,
    /// Empty if the content was not wanted.
    pub(crate) content: Vec<u8>,
}

impl Block {
    pub(crate) fn read_all<R: Read>(reader: &mut R) -> Result<Block> {
        let mut block = Block::read_header(reader)?;
        block.content = read_vec(reader, block.size as usize)?;
        Ok(block)
    }

    fn read_header<R: Read>(reader: &mut R) -> Result<Block> {
        let head = read_u8(reader)?;
        let size = read_u24_be(reader)?;
        Ok(Block { kind: head & 0x7f, last: head & 0x80 != 0, size, content: Vec::new() })
    }
}

