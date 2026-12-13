## GT Files 0.0.11 for Windows and Linux

- Click the current folder name or empty address bar space, or press `Ctrl+L`, to select the full path.
- Press Enter in any advanced search field to run the search with the same validation as the Search button.
- Drag files from the list or a search result heading into another app. Cross the window edge to start a native transfer on Windows, Wayland or X11. No extra key or helper app is required.

## Linux performance · 0.0.10 vs 0.0.11

Six runs per version after warm-up. Search time changed little. Median copy time and CPU time per frame increased. The ranges overlap for all three operations, so these measurements do not establish a consistent speedup.

![Linux performance · 0.0.10 vs 0.0.11](https://raw.githubusercontent.com/germanohs/gtfiles/v0.0.11/docs/benchmark/v0.0.11/times.png)

| Operation | 0.0.10 | 0.0.11 | Time change |
|---|---:|---:|---:|
| Literal search | 70.54 ms | 70.85 ms | +0.4% |
| Results panel · CPU/frame | 0.310 ms | 0.510 ms | +64.4% |
| Copy · 3.61 GB | 1494.6 ms | 1752.1 ms | +17.2% |

[CSV](https://raw.githubusercontent.com/germanohs/gtfiles/v0.0.11/docs/benchmark/v0.0.11/medicoes.csv)

On December 13, 2026 we alternated native builds on an Intel Core i9-14900HX with Btrfs. Round 0 warmed the cache and was excluded. Time change is the ratio of the medians minus one, expressed as a percentage.

- Literal search for `cod-estabel` without an index examined 123,966 files. Both versions returned the same fingerprint and 9,902 matching lines.
- The `no-undo` result set contained 94,766 files and 1,997,187 matching lines. Each run used the median of ten CPU timings for the 1500 × 480 egui panel across four scroll positions. This excludes GPU presentation and input latency.
- Copying 3,612,101,379 bytes on the same volume can benefit from Btrfs reflinks. SHA-256 checks covered all 123,966 files in both warm-up copies. The source file list, sizes, modes and modification times remained unchanged.

Windows x64 was cross-compiled with MinGW-w64. Interactive transfers on Windows, KDE Wayland and X11 still need desktop validation.
