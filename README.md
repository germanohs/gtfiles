<p align="center"><img src="assets/icons/br.gt.Files-128.png" width="88" alt="GT Files"></p>

<h1 align="center">GT Files</h1>

<p align="center"><strong>A Rust file manager for Windows and Linux</strong></p>

**English** · [Português](README.pt-BR.md) · [v0.0.14](https://github.com/germanohs/gtfiles/releases/tag/v0.0.14) · [Manual](docs/MANUAL.md) · [Benchmarks](docs/benchmark/README.md) · [MIT](LICENSE)

Browse folders in tabs, copy files in parallel and search inside a source tree. Read highlighted matches in place, then drag a file straight from the results into your editor.

## Download 0.0.14

| Platform | Download | After extraction |
|---|---|---|
| Windows x64 | [GTFiles.exe · ZIP](https://github.com/germanohs/gtfiles/releases/download/v0.0.14/GTFiles-0.0.14-windows-x86_64.zip) | Run `GTFiles.exe` |
| Linux x64 | [GTFiles · tar.gz](https://github.com/germanohs/gtfiles/releases/download/v0.0.14/GTFiles-0.0.14-linux-x86_64.tar.gz) | Run `./GTFiles` |

[Source code · ZIP](https://github.com/germanohs/gtfiles/releases/download/v0.0.14/GTFiles-0.0.14-source.zip) · [SHA-256](https://github.com/germanohs/gtfiles/releases/download/v0.0.14/SHA256SUMS) · [Release notes](https://github.com/germanohs/gtfiles/releases/tag/v0.0.14)

Both archives include English and Portuguese manuals. The Windows build was cross-compiled with MinGW-w64 and awaits interactive testing on Windows.

![Tabbed file browser in dark mode](docs/images/01_explorador_escuro.png)

## Working with files

| Task | How to do it |
|---|---|
| Jump to a folder | Click the current folder name or press `Ctrl+L` to select the full path. |
| Search a project | Choose literal text, a regular expression or a Boolean query. Press Enter in a search field. |
| Review matches | Scroll the virtualized list, open a file or copy its path from the file heading. |
| Send files to another app | Drag across the window edge on Windows, Wayland or X11. Use `Ctrl+Shift+C` to copy paths as text. |
| Track transfers | See progress, throughput and time remaining for concurrent jobs on the Operations page. |

You can also search documents, manage archives with 7-Zip and connect to network shares. The [manual](docs/MANUAL.md) covers keyboard shortcuts, optional tools and platform differences.

## What changed in 0.0.14

On Windows, files of 1 GiB or more are now copied without the system cache, in 16 MiB blocks. **A 4.3 GB file copies in 0.93 s instead of 1.77 s**, and deleting the copy right afterwards takes about 1 ms instead of 0.27 s, because no cached data is left to throw away. Smaller files keep the previous path: with many files copied in parallel, the cache was as fast or faster.

### Windows: GT Files against File Explorer, robocopy and RustyFiles

![Copy and delete times on Windows: GT Files 0.0.14 and 0.0.13, RustyFiles, File Explorer and robocopy](docs/benchmark/v0.0.14/windows.svg)

| Copy on Windows | GT Files 0.0.14 | GT Files 0.0.13 | [RustyFiles](https://github.com/gelenmedya/rustyfiles) | File Explorer | `robocopy /MT:128` |
|---|---:|---:|---:|---:|---:|
| 10,000 small files (40 MB) | **1.16 s** | 1.22 s | 1.72 s | 9.15 s | 1.55 s |
| 150 media files (3.3 GB) | 0.32 s | 0.33 s | 0.46 s | 0.83 s | **0.31 s** |
| One 1.5 GB file | **0.33 s** | 0.47 s | **0.33 s** | 0.35 s | **0.33 s** |
| One 4.3 GB file | **0.93 s** | 1.77 s | 1.35 s | 1.38 s | 1.39 s |

GT Files copied the small files 7.9 times faster than File Explorer and 1.3 times faster than `robocopy` with 128 threads. On the media files and the 1.5 GB file, GT Files, RustyFiles and `robocopy` are within 0.02 s of each other. Windows Server 2025 virtual machine, copying within the same virtual disk and then deleting the copy for good. Each program ran without a window, in alternating order; File Explorer ran through its own copy engine (`IFileOperation`, which Copy and Paste call), with no prompts. Median of 5 runs, 9 for the two large files. RustyFiles was built from its source at commit c1114dd with the same MinGW-w64 target. Real disks, hard drives and USB sticks were not tested. [Delete times and raw data](docs/benchmark/README.md#windows--0014)

### Linux: GT Files against cp, rsync, Nautilus and Dolphin

![Copy and delete times for the Fontes folder on Linux: GT Files, cp, rsync, rm, Nautilus and Dolphin](docs/benchmark/v0.0.14/linux.svg)

| Fontes folder, 123,966 files (3.6 GB) | Copy | Delete |
|---|---:|---:|
| **GT Files 0.0.14** | **1.20 s** | **1.27 s** |
| `cp -a` / `rm -rf` | 1.54 s | 1.37 s |
| Nautilus | 3.53 s | 6.22 s |
| `rsync -a` | 8.77 s | |
| Dolphin | 247.95 s | 1.34 s |

Same NVMe drive with Btrfs, so every program except `rsync` cloned the blocks instead of writing 3.6 GB. Warm read cache, median of 3 runs with the order changing every run, in a private session with a virtual KWin screen. Every copy was checked: byte by byte in the first run, by file count and size in the others. The delete times are close: GT Files, Dolphin and `rm` are within 0.1 s. [Raw data](docs/benchmark/README.md#linux--0014)

## What changed in 0.0.13

Search readers collect matches independently and reuse the first match to build short previews. On supported hybrid Linux processors, large copies within one Btrfs volume prefer performance cores.

**104,545 files per second** in the local copy test. Median time fell from 1.402 s to 1.186 s for 123,966 files totaling 3.61 GB. Version 0.0.13 finished first in seven of eight paired runs.

![Copy and search times on Linux](docs/benchmark/v0.0.13/times.png)

Linux on an Intel Core i9-14900HX with a Samsung 9100 PRO. Eight runs per version after warm-up, with alternating order. Copying within Btrfs can use reflinks. Search used 32 readers without an index. The small search differences varied across runs.

For mixed encodings, use **Auto (UTF-8 → ISO-8859-1)**. It found 176,824 lines for `cod-estabel` versus 9,902 in strict mode. Compare times within the same mode.

[Full results, thread scaling, SSD tests and historical comparisons](docs/benchmark/README.md)

## Inside the app

| Advanced search | Performance settings |
|---|---|
| ![Search](docs/images/04_pesquisa_escuro.png) | ![Settings](docs/images/08_desempenho_threads.png) |

## Build from source

On Linux, install stable Rust, Clang, LLD and OpenGL development libraries. The following commands preserve the release number.

```bash
git clone --branch v0.0.14 https://github.com/germanohs/gtfiles.git
cd gtfiles
cargo test --locked
GT_NO_BUMP=1 cargo build --release --locked
./target/release/GTFiles
```

Local Linux builds target the host CPU. For Windows x64 from Linux, install MinGW-w64 and run the following commands.

```bash
rustup target add x86_64-pc-windows-gnu
GT_NO_BUMP=1 cargo build --release --locked --target x86_64-pc-windows-gnu
```

## License

[MIT](LICENSE) · [Phosphor Icons · MIT](assets/fonts/LICENSE-MIT) · [Apache 2.0](assets/fonts/LICENSE-APACHE)
