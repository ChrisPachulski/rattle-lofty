<h1 align="center">rattle_lofty</h1>

<p align="center"><em>A song's file says what it is called and who made it. This reads that, and the cover too.</em></p>

Titles, artists, covers, durations and more from audio files, for [Rattle](https://github.com/anthropics/rattle) and Rust, with no
outside dependencies: a port of the reading half of [lofty](https://github.com/Serial-ATA/lofty-rs) 0.25.5 under the same names.

## Features

- **Reads twelve formats.** Every text, link and number that lofty gives a key, all covers, and duration, bitrates, sample
  rate, bit depth and channels. The formats are listed below the example.
- **No file can break its parsers.** They are proved to end, and never to panic, whatever the bytes are. See "Proof status".
- **Writes covers in four.** MP3, AAC, FLAC and MP4.
- **The names you know.** `Probe`, `Tag`, `Accessor`, `ItemKey` and `read_from_path`, as in lofty.
- **Checked against the original.** `oracle/` holds it against lofty 0.25.5, and [bench/RESULTS.md](bench/RESULTS.md) has the speed of both.

## Usage

With Bazel, in your `MODULE.bazel`:

```starlark
bazel_dep(name = "rattle")
local_path_override(module_name = "rattle", path = "/path/to/rattle/rattle")

bazel_dep(name = "rattle_lofty")
git_override(module_name = "rattle_lofty", remote = "https://github.com/ChrisPachulski/rattle-lofty.git", branch = "main")

bazel_dep(name = "rattle_flate2")
git_override(module_name = "rattle_flate2", remote = "https://github.com/ChrisPachulski/rattle-flate2.git", branch = "main")
```

and `"@rattle_lofty//:rattle_lofty"` in the `deps` of your crate. `rattle` is the `rattle/` folder of a checkout of
[Rattle](https://github.com/anthropics/rattle) whose compiler is built; change its path in this repository's
`MODULE.bazel` too if you build here.

With cargo (Rust 2024 edition; tested with 1.96): `rattle_lofty = { git = "https://github.com/ChrisPachulski/rattle-lofty" }`.

To build this repository itself with Bazel, clone [rattle-flate2](https://github.com/ChrisPachulski/rattle-flate2) beside it.

```rust
use rattle_lofty::prelude::*;

let file = rattle_lofty::read_from_path("song.mp3")?;
println!("{:?}", file.properties().duration());
if let Some(tag) = file.primary_tag() {
    println!("{:?} by {:?}, track {:?}", tag.title(), tag.artist(), tag.track());
    println!("{:?}", tag.get_string(ItemKey::AlbumArtist));
    for picture in tag.pictures() {
        println!("{:?}, {} bytes", picture.pic_type(), picture.data().len());
    }
}
```

It reads AAC, AIFF, APE, FLAC, MP4, MPEG, Musepack, Ogg Opus, Ogg Speex, Ogg Vorbis, WAV and WavPack files.

## How it works

```mermaid
%%{init: {"flowchart": {"defaultRenderer": "elk"}} }%%
flowchart TD
    file[/"audio file"/] --> probe["Probe: the type of the file"]
    probe --> read["Probe::read: a reader for each format"]
    read --> tags["TaggedFile::tags"]
    tags --> items[\"Tag: title, artist, items, pictures"/]
    read --> properties[\"AudioFile::properties"/]
```

## What was tested

- 6 unit tests, which pass under rustc (`cargo test`) and under Rattle (`bazel test //:rattle_lofty_test`).
- 4 tests in `oracle/` against lofty 0.25.5, all passing: `cd oracle && CASES=200000 cargo test --release`. One compares types, tags and
  pictures of 800,000 files, a quarter whole and the rest damaged. One compares every item, accessor and property, with properties
  on and off, in 800,000 more. One compares the bytes of 58,192 files after writing. Files that
  lofty gives no answer for count as refused in the first and are not compared in the second. `SEED=5` makes other files.
- `bench/` prints the same checksum when rustc and when Rattle compiled it.

## Proof status

`bazel build //:rattle_lofty` proves this crate, with no axiom and nothing marked `unproved`. What that means differs by part:

- **The parsers**, all of `src/read/`, are `#[total]`: for any bytes they end and do not panic. They read through the trait `Source`,
  and the proof takes it that the source's own methods end and do not panic. In `src/probe.rs` those call your `Read + Seek`.
- **The pieces they give** are in the input. The contracts say where each piece of text or data that a parser cuts out came from: `bytes::part`
  gives `take count (drop at data.now)`, `comments::split` gives a key and a value with
  `comment.now ≡ key.now ++ 61 ∷ value.now`, and `id3::Body::take`, which ID3v2 frames are read with, gives
  `self.old.left.now ≡ part.now ++ self.new.left.now`. `specs/Parts.antt` has `IsPart`, which others use.
- **The rest**, in `.rs` files, is proved to be memory safe and no more: telling the type of a file (`file.rs`, `probe.rs`) and writing
  (`write*.rs`). That code may panic or not end.

Not proved: that a title is the right title, which the oracle tests instead; the unit tests; and builds by cargo, which compile
`cargo/`, the same code without its contracts. `perl twins.pl` writes that folder from `src/`.

## Limits

- Ratings (ID3v2's `POPM` and its likes) are left out.
- It writes covers only, no titles or other items, and only to MP3, AAC, FLAC and MP4 files.
- A tag that does not fit in memory ends the program, as in any Rust code.
- It refuses ID3v2 chapters nested more than 32 deep, and AAC frames that declare no content.
- After a compressed ID3v2 frame of more than 32 KB (or 8 KB if it is unsynchronised too) with something behind its last field, lofty looks for
  the next frame in the wrong place. This crate finds it, so the two can differ. `oracle/` has such a file, and makes no others.
- Where an ID3v2 tag ends the file and gets shorter, the file that this crate writes is not the one that lofty writes.
- x86-64 Linux is the only platform that was tested.

## Credits

This is a port of lofty and ogg_pager by Serial-ATA, used under the MIT License. Their notice is in `NOTICE`.
What was added is under the MIT License in `LICENSE`.
