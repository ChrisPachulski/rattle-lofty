<h1 align="center">rattle_lofty</h1>

<p align="center"><em>The cover is inside the song's file. This takes it out.</em></p>

Cover pictures in the tags of audio files, for [Rattle](https://github.com/anthropics/rattle) and Rust, with no outside
dependencies: a port of that part of [lofty](https://github.com/Serial-ATA/lofty-rs) 0.25.5 under the same names.

## Features

- **Reads twelve formats.** They are listed below the example.
- **Writes four.** MP3, AAC, FLAC and MP4.
- **The names you know.** `Probe`, `Tag`, `Picture` and `read_from_path`, as in lofty.
- **Checked against the original.** `oracle/` holds it against lofty 0.25.5.

## Usage

With Bazel, in your `MODULE.bazel`:

```starlark
bazel_dep(name = "rattle")
local_path_override(module_name = "rattle", path = "/path/to/rattle/rattle")

bazel_dep(name = "rattle_lofty")
git_override(
    module_name = "rattle_lofty",
    remote = "https://github.com/ChrisPachulski/rattle-lofty.git",
    branch = "main",  # or pin it: commit = "..."
)

bazel_dep(name = "rattle_flate2")
git_override(
    module_name = "rattle_flate2",
    remote = "https://github.com/ChrisPachulski/rattle-flate2.git",
    branch = "main",  # or pin it: commit = "..."
)
```

and `"@rattle_lofty//:rattle_lofty"` in the `deps` of your crate. `rattle` is the `rattle/` folder of a checkout of
[Rattle](https://github.com/anthropics/rattle) whose compiler is built; change its path in this repository's
`MODULE.bazel` too if you build here.

With cargo (Rust 2024 edition; tested with 1.96): `rattle_lofty = { git = "https://github.com/ChrisPachulski/rattle-lofty" }`.

To build this repository itself with Bazel, clone [rattle-flate2](https://github.com/ChrisPachulski/rattle-flate2) beside it.

```rust
use rattle_lofty::prelude::*;

let file = rattle_lofty::read_from_path("song.mp3")?;
for tag in file.tags() {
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
    tags --> pictures[\"Tag::pictures"/]
```

## What was tested

- 6 unit tests, which pass under rustc (`cargo test`) and under Rattle (`bazel test //:rattle_lofty_test`).
- 2 tests in `oracle/` against lofty 0.25.5, both passing: `cd oracle && cargo test --release`. They compare what both
  read from 100,000 files made by the test and from 300,000 damaged copies, and the bytes of 57,668 files after writing.
- `bench/` prints the same checksum when rustc and when Rattle compiled it. No speed is claimed here.

## Proof status

The Rattle build of this crate and of its tests is proved (`bazel build //:rattle_lofty` checks it), with Rattle at commit
`3237c149`. For `.rs` files such a proof means memory safety, no undefined behaviour, and nothing more. There are no
contracts here, so nothing is proved about what the functions return, and the code can still panic, run forever or
give wrong answers. Builds by cargo are not covered. `rattle_flate2`, which this crate depends on, is proved in the same way.

## Limits

- Pictures only: no titles, artists or other items, and no audio properties. Use lofty for those.
- It writes pictures to MP3, AAC, FLAC and MP4 files only.
- For some FLAC and Ogg files the result is not lofty's: this crate returns an error for them.
- Where an ID3v2 tag ends the file and gets shorter, the file that this crate writes is not the one that lofty writes.
- x86-64 Linux is the only platform that was tested.

## Credits

This is a port of lofty and ogg_pager by Serial-ATA, used under the MIT License. Their notice is in `NOTICE`.
What was added is under the MIT License in `LICENSE`.
