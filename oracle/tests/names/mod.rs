//! The names that lofty knows, for the generators.

pub const APE: &[&str] = &[
    "Album", "DiscSubtitle", "Grouping", "Title", "Subtitle", "WORKTITLE", "MOVEMENTNAME", "MOVEMENT",
    "MOVEMENTTOTAL", "RELEASECOUNTRY", "ALBUMSORT", "ALBUMARTISTSORT", "TITLESORT", "ARTISTSORT",
    "Album Artist", "ALBUMARTIST", "ALBUMARTISTS", "ALBUM ARTISTS", "Artist", "Artists", "Arranger",
    "Writer", "Composer", "Conductor", "Director", "Engineer", "Lyricist", "DjMixer", "Mixer", "Performer",
    "Producer", "Label", "MixArtist", "Disc", "Track", "Year", "ORIGINALYEAR", "RELEASEDATE", "ISRC",
    "Barcode", "ACOUSTID_ID", "ACOUSTID_FINGERPRINT", "CatalogNumber", "Compilation", "Media", "EncodedBy",
    "REPLAYGAIN_ALBUM_GAIN", "REPLAYGAIN_ALBUM_PEAK", "REPLAYGAIN_TRACK_GAIN", "REPLAYGAIN_TRACK_PEAK",
    "Genre", "Color", "Mood", "Copyright", "Comment", "language", "Script", "Lyrics", "UnsyncedLyrics",
    "MUSICBRAINZ_TRACKID", "MUSICBRAINZ_RELEASETRACKID", "MUSICBRAINZ_ALBUMID",
    "MUSICBRAINZ_RELEASEGROUPID", "MUSICBRAINZ_ARTISTID", "MUSICBRAINZ_ALBUMARTISTID", "MUSICBRAINZ_WORKID",
    "MUSICBRAINZ_ALBUMTYPE",
];

pub const ID3V2: &[&str] = &[
    "TALB", "TSST", "TIT1", "GRP1", "TIT2", "TIT3", "TOAL", "TOPE", "TOLY", "TSOA", "TSO2", "TSOT", "TSOP",
    "TSOC", "TPE2", "ALBUMARTIST", "ALBUM ARTIST", "ALBUMARTISTS", "ALBUM ARTISTS", "TPE1", "ARTISTS",
    "TEXT", "TCOM", "TPE3", "DIRECTOR", "TIPL", "TPUB", "TRSN", "TRSO", "TPE4", "TPOS", "TRCK", "POPM",
    "ITUNESADVISORY", "TDRC", "TDOR", "TSRC", "BARCODE", "Acoustid Id", "Acoustid Fingerprint",
    "CATALOGNUMBER", "WORK", "MVNM", "MVIN", "TCMP", "PCST", "TOWN", "TDTG", "TLEN", "TOFN", "TMED", "TENC",
    "TSSE", "TDEN", "REPLAYGAIN_ALBUM_GAIN", "REPLAYGAIN_ALBUM_PEAK", "REPLAYGAIN_TRACK_GAIN",
    "REPLAYGAIN_TRACK_PEAK", "WOAF", "WOAS", "WCOM", "WCOP", "WOAR", "WORS", "WPAY", "WPUB", "TCON", "TKEY",
    "COLOR", "TMOO", "TBPM", "TCOP", "TDES", "TCAT", "WFED", "TDRL", "TGID", "TKWD", "COMM", "TLAN", "USLT",
    "UFID", "MusicBrainz Release Track Id", "MusicBrainz Album Id", "MusicBrainz Release Group Id",
    "MusicBrainz Artist Id", "MusicBrainz Album Artist Id", "MusicBrainz Work Id", "MusicBrainz Album Type",
    "MusicBrainz Album Release Country",
];

pub const ILST: &[&str] = &[
    "\u{a9}alb", "----:com.apple.iTunes:DISCSUBTITLE", "tvsh", "\u{a9}grp", "\u{a9}nam",
    "----:com.apple.iTunes:SUBTITLE", "\u{a9}wrk", "\u{a9}mvn", "\u{a9}mvi", "\u{a9}mvc", "soal", "soaa",
    "sonm", "soar", "sosn", "soco", "aART", "----:com.apple.iTunes:ALBUMARTISTS", "\u{a9}ART",
    "----:com.apple.iTunes:ARTISTS", "\u{a9}wrt", "\u{a9}dir", "----:com.apple.iTunes:CONDUCTOR",
    "----:com.apple.iTunes:ENGINEER", "----:com.apple.iTunes:LYRICIST", "----:com.apple.iTunes:DJMIXER",
    "----:com.apple.iTunes:MIXER", "----:com.apple.iTunes:PRODUCER", "----:com.apple.iTunes:LABEL",
    "----:com.apple.iTunes:REMIXER", "disk", "trkn", "rate", "rtng", "\u{a9}day",
    "----:com.apple.iTunes:ORIGINALDATE", "----:com.apple.iTunes:RELEASEDATE", "----:com.apple.iTunes:ISRC",
    "----:com.apple.iTunes:BARCODE", "----:com.apple.iTunes:Acoustid Id",
    "----:com.apple.iTunes:Acoustid Fingerprint", "----:com.apple.iTunes:CATALOGNUMBER", "cpil", "pcst",
    "----:com.apple.iTunes:MEDIA", "\u{a9}enc", "\u{a9}too", "\u{a9}gen", "----:com.apple.iTunes:COLOR",
    "----:com.apple.iTunes:MOOD", "tmpo", "----:com.apple.iTunes:BPM", "----:com.apple.iTunes:initialkey",
    "----:com.apple.iTunes:replaygain_album_gain", "----:com.apple.iTunes:replaygain_album_peak",
    "----:com.apple.iTunes:replaygain_track_gain", "----:com.apple.iTunes:replaygain_track_peak", "cprt",
    "----:com.apple.iTunes:LICENSE", "ldes", "catg", "purl", "egid", "keyw", "\u{a9}cmt", "desc",
    "----:com.apple.iTunes:LANGUAGE", "----:com.apple.iTunes:SCRIPT", "\u{a9}lyr", "xid ",
    "----:com.apple.iTunes:MusicBrainz Track Id", "----:com.apple.iTunes:MusicBrainz Release Track Id",
    "----:com.apple.iTunes:MusicBrainz Album Id", "----:com.apple.iTunes:MusicBrainz Release Group Id",
    "----:com.apple.iTunes:MusicBrainz Artist Id", "----:com.apple.iTunes:MusicBrainz Album Artist Id",
    "----:com.apple.iTunes:MusicBrainz Work Id", "----:com.apple.iTunes:MusicBrainz Album Type",
    "----:com.apple.iTunes:MusicBrainz Album Release Country",
];

pub const RIFF: &[&str] = &[
    "IPRD", "INAM", "IART", "IWRI", "IMUS", "IPRO", "IPRT", "ITRK", "IFRM", "IRTD", "ICRD", "TLEN", "ISRF",
    "ITCH", "ISFT", "IGNR", "ICOP", "ICMT", "ILNG", "ICNT",
];

pub const VORBIS: &[&str] = &[
    "ALBUM", "DISCSUBTITLE", "GROUPING", "TITLE", "SUBTITLE", "WORK", "MOVEMENTNAME", "MOVEMENT",
    "MOVEMENTTOTAL", "RELEASECOUNTRY", "ALBUMSORT", "ALBUMARTISTSORT", "TITLESORT", "ARTISTSORT",
    "ALBUMARTIST", "ALBUM ARTIST", "ALBUMARTISTS", "ALBUM ARTISTS", "ARTIST", "ARTISTS", "ARRANGER",
    "AUTHOR", "WRITER", "COMPOSER", "CONDUCTOR", "DIRECTOR", "ENGINEER", "LYRICIST", "DJMIXER", "MIXER",
    "PERFORMER", "PRODUCER", "PUBLISHER", "LABEL", "ORGANIZATION", "REMIXER", "MIXARTIST", "DISCNUMBER",
    "DISCTOTAL", "TOTALDISCS", "TRACKNUMBER", "TRACKTOTAL", "TOTALTRACKS", "RATING", "DATE", "YEAR",
    "ORIGINALDATE", "ORIGINALYEAR", "RELEASEDATE", "ISRC", "BARCODE", "ACOUSTID_ID", "ACOUSTID_FINGERPRINT",
    "CATALOGNUMBER", "COMPILATION", "MEDIA", "ENCODEDBY", "ENCODED-BY", "ENCODED_BY", "ENCODER", "ENCODING",
    "ENCODERSETTINGS", "REPLAYGAIN_ALBUM_GAIN", "REPLAYGAIN_ALBUM_PEAK", "REPLAYGAIN_TRACK_GAIN",
    "REPLAYGAIN_TRACK_PEAK", "R128_TRACK_GAIN", "R128_ALBUM_GAIN", "GENRE", "COLOR", "MOOD", "BPM",
    "INITIALKEY", "KEY", "COPYRIGHT", "LICENSE", "COMMENT", "DESCRIPTION", "LANGUAGE", "SCRIPT", "LYRICS",
    "UNSYNCEDLYRICS", "MUSICBRAINZ_TRACKID", "MUSICBRAINZ_RELEASETRACKID", "MUSICBRAINZ_ALBUMID",
    "MUSICBRAINZ_RELEASEGROUPID", "MUSICBRAINZ_ARTISTID", "MUSICBRAINZ_ALBUMARTISTID", "MUSICBRAINZ_WORKID",
    "RELEASETYPE",
];
