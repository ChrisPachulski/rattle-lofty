# Benchmark results

Jan 1 2027, 2:17 AM PST. Linux x86-64 container, Intel Core i9-10910 (20 logical CPUs), rustc 1.96.1. Other jobs in the
container waited (`slot-measure`), but the load average was still 23 to 27, so treat gaps under about 15% as even.
Each number is the median time of one call in microseconds over 7 runs, for a file in memory. All columns are cargo builds.

| Workload | rattle_lofty | lofty 0.25.5 | id3 1.17.6 | metaflac 0.2.8 | mp4ameta 0.13.0 |
|---|---|---|---|---|---|
| mp3 cover3K tags | 4.6 | 6.5 | 4.5 |  |  |
| mp3 cover3K tags + properties | 5.8 | 6.9 |  |  |  |
| flac cover3K tags | 3.7 | 3.7 |  | 3.8 |  |
| flac cover3K tags + properties | 3.6 | 3.4 |  |  |  |
| m4a cover3K tags | 4.6 | 4.0 |  |  |  |
| m4a cover3K tags + properties | 5.4 | 5.1 |  |  | 2.1 |
| opus tags | 3.7 | 3.4 |  |  |  |
| opus tags + properties | 8.3 | 14.2 |  |  |  |
| mp3 cover300K tags | 35.1 | 27.9 | 42.4 |  |  |
| mp3 cover300K tags + properties | 35.1 | 28.7 |  |  |  |
| flac cover300K tags | 35.9 | 41.5 |  | 37.5 |  |
| flac cover300K tags + properties | 33.8 | 43.2 |  |  |  |
| m4a cover300K tags | 40.7 | 41.2 |  |  |  |
| m4a cover300K tags + properties | 42.1 | 42.0 |  |  | 22.4 |

- **Faster than lofty**: small MP3 files, Opus with properties, and FLAC with a large cover.
- **Slower than lofty**: MP3 with a large cover by about a quarter, and tags of small M4A files by about a sixth.
- mp4ameta is about twice as fast as either on M4A files.
- id3 and metaflac read tags only. mp4ameta always reads both.

`cd bench/versus && cargo run --release` gives this table. `bazel build //bench:bench_lofty` and `cd bench && cargo run --release`
time 10,000 reads of fixed files with each compiler, and print the same checksum.

## All runs, in nanoseconds

```text
load before: 26.60 23.00 16.16 5/1894 82142
mp3_cover3K_tags rattle_lofty 4584 [4614, 4712, 4640, 4538, 4556, 4584, 4578]
mp3_cover3K_tags lofty 6549 [7030, 6565, 6313, 6587, 6435, 6375, 6549]
mp3_cover3K_tags id3 4526 [4328, 4259, 4851, 5319, 4979, 4526, 4218]
mp3_cover3K_tags+properties rattle_lofty 5781 [5315, 5673, 6163, 6084, 5488, 5795, 5781]
mp3_cover3K_tags+properties lofty 6913 [6974, 6913, 7148, 7012, 6685, 6702, 6807]
flac_cover3K_tags rattle_lofty 3675 [3448, 3668, 3842, 3675, 3991, 3722, 3533]
flac_cover3K_tags lofty 3661 [4511, 3384, 4403, 3661, 3498, 3793, 3427]
flac_cover3K_tags metaflac 3782 [3782, 3828, 3852, 3694, 3650, 3753, 3916]
flac_cover3K_tags+properties rattle_lofty 3647 [3647, 3766, 3802, 3581, 3651, 3564, 3530]
flac_cover3K_tags+properties lofty 3373 [3428, 3585, 3373, 3334, 3509, 3315, 3368]
m4a_cover3K_tags rattle_lofty 4635 [4759, 4883, 4398, 4290, 4635, 4589, 5181]
m4a_cover3K_tags lofty 3973 [4352, 4098, 3946, 4222, 3954, 3973, 3909]
m4a_cover3K_tags+properties rattle_lofty 5383 [5305, 5387, 5684, 5378, 5518, 5333, 5383]
m4a_cover3K_tags+properties lofty 5075 [4612, 5810, 4910, 4614, 5075, 5710, 5496]
m4a_cover3K_tags+properties mp4ameta 2123 [2312, 2123, 2104, 2102, 2138, 2174, 2084]
opus_tags rattle_lofty 3741 [3556, 3445, 3741, 4192, 3884, 4606, 3534]
opus_tags lofty 3363 [3317, 3421, 3363, 3490, 3323, 3337, 3634]
opus_tags+properties rattle_lofty 8289 [9063, 9795, 9440, 7824, 7831, 8289, 7877]
opus_tags+properties lofty 14226 [15837, 14226, 14648, 14117, 14269, 14107, 13973]
mp3_cover300K_tags rattle_lofty 35097 [33219, 35919, 32961, 34732, 36754, 35097, 38200]
mp3_cover300K_tags lofty 27890 [28105, 28686, 27890, 28393, 27680, 27402, 27596]
mp3_cover300K_tags id3 42435 [38848, 37601, 42435, 47322, 43363, 43429, 40106]
mp3_cover300K_tags+properties rattle_lofty 35074 [33570, 35074, 35418, 34580, 34800, 39444, 40506]
mp3_cover300K_tags+properties lofty 28668 [31769, 28668, 29607, 27925, 31706, 28048, 27869]
flac_cover300K_tags rattle_lofty 35864 [32617, 36300, 39664, 35864, 34363, 36003, 33061]
flac_cover300K_tags lofty 41545 [41545, 39345, 38720, 40036, 42948, 49353, 46525]
flac_cover300K_tags metaflac 37528 [37257, 36045, 37528, 35133, 38323, 39913, 39098]
flac_cover300K_tags+properties rattle_lofty 33842 [33467, 34185, 33842, 35283, 32890, 31884, 36707]
flac_cover300K_tags+properties lofty 43226 [51096, 49388, 41458, 40657, 41194, 43849, 43226]
m4a_cover300K_tags rattle_lofty 40660 [43440, 39639, 41186, 39160, 40368, 41180, 40660]
m4a_cover300K_tags lofty 41221 [39837, 41002, 39440, 41221, 41964, 41361, 42182]
m4a_cover300K_tags+properties rattle_lofty 42128 [42956, 40769, 40769, 41297, 42499, 45946, 42128]
m4a_cover300K_tags+properties lofty 41968 [41968, 42745, 41678, 41842, 40199, 46815, 46254]
m4a_cover300K_tags+properties mp4ameta 22445 [20455, 18933, 22044, 22445, 27526, 26488, 25274]
--- compiled by Rattle
audio_tags_read 10000 16139926 9b4f789891cfc415
audio_tags_read 10000 12533218 9b4f789891cfc415
audio_tags_read 10000 14779601 9b4f789891cfc415
audio_tags_read 10000 13175880 9b4f789891cfc415
audio_tags_read 10000 12397431 9b4f789891cfc415
audio_tags_read 10000 11574770 9b4f789891cfc415
audio_tags_read 10000 11421033 9b4f789891cfc415
--- the same by cargo
audio_tags_read 10000 15769350 9b4f789891cfc415
audio_tags_read 10000 15846626 9b4f789891cfc415
audio_tags_read 10000 17026571 9b4f789891cfc415
audio_tags_read 10000 15492490 9b4f789891cfc415
audio_tags_read 10000 14629397 9b4f789891cfc415
audio_tags_read 10000 15690693 9b4f789891cfc415
audio_tags_read 10000 14165012 9b4f789891cfc415
load after: 23.06 22.36 16.03 1/1851 82216
```
