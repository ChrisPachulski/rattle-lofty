// Written by twins.pl from src/properties.rt: change that one.
//! What a file says of its audio.

use std::time::Duration;

/// The places of a file's channels, a bit for each.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ChannelMask(pub(crate) u32);

impl ChannelMask {
    pub const FRONT_LEFT: ChannelMask = ChannelMask(1);
    pub const FRONT_RIGHT: ChannelMask = ChannelMask(1 << 1);
    pub const FRONT_CENTER: ChannelMask = ChannelMask(1 << 2);
    pub const LOW_FREQUENCY: ChannelMask = ChannelMask(1 << 3);
    pub const BACK_LEFT: ChannelMask = ChannelMask(1 << 4);
    pub const BACK_RIGHT: ChannelMask = ChannelMask(1 << 5);
    pub const FRONT_LEFT_OF_CENTER: ChannelMask = ChannelMask(1 << 6);
    pub const FRONT_RIGHT_OF_CENTER: ChannelMask = ChannelMask(1 << 7);
    pub const BACK_CENTER: ChannelMask = ChannelMask(1 << 8);
    pub const SIDE_LEFT: ChannelMask = ChannelMask(1 << 9);
    pub const SIDE_RIGHT: ChannelMask = ChannelMask(1 << 10);

    pub const fn bits(self) -> u32 {
        self.0
    }

    /// The channels that an Opus file has if it has so many.
    pub(crate) fn from_opus_channels(channels: u8) -> Option<ChannelMask> {
        match channels {
            1 => Some(ChannelMask(0b100)),
            2 => Some(ChannelMask(0b11)),
            3 => Some(ChannelMask(0b111)),
            4 => Some(ChannelMask(0b11_0011)),
            5 => Some(ChannelMask(0b11_0111)),
            6 => Some(ChannelMask(0b11_1111)),
            7 => Some(ChannelMask(0b111_0000_1111)),
            8 => Some(ChannelMask(0b110_0011_1111)),
            _ => None,
        }
    }

    /// The same for an MP4 file.
    pub(crate) fn from_mp4_channels(channels: u8) -> Option<ChannelMask> {
        match channels {
            7 => Some(ChannelMask(0b110_0011_1111)),
            8 => None,
            _ => ChannelMask::from_opus_channels(channels),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FileProperties {
    pub(crate) duration: Duration,
    pub(crate) overall_bitrate: Option<u32>,
    pub(crate) audio_bitrate: Option<u32>,
    pub(crate) sample_rate: Option<u32>,
    pub(crate) bit_depth: Option<u8>,
    pub(crate) channels: Option<u8>,
    pub(crate) channel_mask: Option<ChannelMask>,
}

impl FileProperties {
    /// What nothing is known of.
    pub(crate) fn unknown() -> FileProperties {
        FileProperties {
            duration: Duration::from_millis(0),
            overall_bitrate: None,
            audio_bitrate: None,
            sample_rate: None,
            bit_depth: None,
            channels: None,
            channel_mask: None,
        }
    }

    pub fn duration(&self) -> Duration {
        self.duration
    }

    /// In kilobits per second, with the file's tags and headers.
    pub fn overall_bitrate(&self) -> Option<u32> {
        self.overall_bitrate
    }

    /// In kilobits per second.
    pub fn audio_bitrate(&self) -> Option<u32> {
        self.audio_bitrate
    }

    /// In hertz.
    pub fn sample_rate(&self) -> Option<u32> {
        self.sample_rate
    }

    /// In bits per sample.
    pub fn bit_depth(&self) -> Option<u8> {
        self.bit_depth
    }

    pub fn channels(&self) -> Option<u8> {
        self.channels
    }

    pub fn channel_mask(&self) -> Option<ChannelMask> {
        self.channel_mask
    }
}
