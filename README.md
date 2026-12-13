# GT Files

**English** | [Português](README.pt-BR.md)

**A multithreaded file manager for Windows and Linux, written in Rust.**

Browse folders in tabs, copy files in parallel and search inside files with highlighted matches. GT Files uses egui with DirectX 12 on Windows and OpenGL on Linux (Wayland or X11).

## GT Files 0.0.11

[Windows x64](https://github.com/germanohs/gtfiles/releases/download/v0.0.11/GTFiles-0.0.11-windows-x86_64.zip) · [Linux x64](https://github.com/germanohs/gtfiles/releases/download/v0.0.11/GTFiles-0.0.11-linux-x86_64.tar.gz) · [Source](https://github.com/germanohs/gtfiles/releases/download/v0.0.11/GTFiles-0.0.11-source.zip) · [SHA-256](https://github.com/germanohs/gtfiles/releases/download/v0.0.11/SHA256SUMS) · [Manual](docs/MANUAL.md)

- Click the current folder name or empty address bar space, or press `Ctrl+L`, to select the full path.
- Press Enter in any advanced search field to run the search with the same validation as the Search button.
- Drag files from the list or a search result heading into another app. Cross the window edge to start a native transfer on Windows, Wayland or X11. No extra key or helper app is required.

## Linux performance · 0.0.10 vs 0.0.11

Six runs per version after warm-up. Search time changed little. Median copy time and CPU time per frame increased. The ranges overlap for all three operations, so these measurements do not establish a consistent speedup.

![Linux performance · 0.0.10 vs 0.0.11](docs/benchmark/v0.0.11/times.png)

| Operation | 0.0.10 | 0.0.11 | Time change |
|---|---:|---:|---:|
| Literal search | 70.54 ms | 70.85 ms | +0.4% |
| Results panel · CPU/frame | 0.310 ms | 0.510 ms | +64.4% |
| Copy · 3.61 GB | 1494.6 ms | 1752.1 ms | +17.2% |

[CSV](docs/benchmark/v0.0.11/medicoes.csv) · [Method](docs/benchmark/README.md)

![Explorer in the dark theme](docs/images/01_explorador_escuro.png)

> The interface is available in Portuguese and English: it follows the system language and can be changed in Settings → Appearance → Language. GT Files was previously called GHS Explorer.

## What runs in parallel

| Task | How GT Files does it |
|---|---|
| **Copy** | A full inventory of the source with several threads, then several files copied at the same time. Destination folders are created in parallel, level by level. The largest files go first in the queue. Each thread keeps its destination folder open, and a new file only gets its name when it is complete. Progress counters are lock-free. |
| **Delete** | Parallel inventory, then deletion folder by folder: each folder is opened once, without following links, and every file is checked and removed by name inside it. Empty folders go last, from the deepest up. |
| **List a folder** | Above 2,048 items, metadata is read with all cores. Above 20,000 items, sorting is parallel too. |
| **Search in subfolders** | Parallel walk: several threads share one stack of folders. |
| **Search inside files** | Parallel reads with SIMD search and early skipping of binary files. |
| **Compute a folder's size** | Up to 32 threads, in the Properties window. |
| **Several operations at once** | Copies, deletions and compressions run together, each with its own speed, remaining time and thread count on the Operations page. |

The number of copy and delete threads can be set from 1 to 64 in **Settings → Performance**, with presets for NVMe and for HDD/USB. On Btrfs the program caps the workers on its own (4 for copying, 2 for deleting), because more threads make the operation slower there.

![Performance section of the Settings page: copy and delete threads and ready-made profiles](docs/images/08_desempenho_threads.png)

## Comparison with Dolphin

The test copies a real work folder, with 122,996 files and 3.6 GB, within the same NVMe disk on Btrfs, with Dolphin (the KDE file manager) and with GT Files. The values are the median of 3 runs of each program, and every copy was verified.

![Time to copy the folder: GT Files 2.5 s, Dolphin 217.1 s](docs/benchmark/copy-benchmark.svg)

| Scenario | Dolphin 26.08.3 | GT Files | Gain |
|---|---:|---:|---:|
| 123 thousand files, with block cloning (the default on Btrfs) | 217.1 s | **2.5 s** | **87.7x** |
| 123 thousand files, without cloning, really writing the 3.6 GB | 216.3 s | **3.4 s** | **64.1x** |
| Small folder, 2,091 files | 0.205 s | **0.076 s** | **2.7x** |

In files per second, GT Files copied about 49,700 files per second with cloning and 36,400 per second when writing the data (1.07 GB/s). Dolphin stayed at about 570 files per second in both scenarios.

The Operations page of GT Files at the end of one of the cloning runs, with the time and the threads used:

![Operations page at the end of the copy: 122,996 files in 2.494 s with 32/8 threads](docs/benchmark/gt-operacoes-clonagem.png)

### What the threads add

The same copy, GT Files only, changing the number of threads in the settings:

![GT Files time by number of threads: from 5.63 s with 1 thread to 2.39 s with the default](docs/benchmark/thread-scaling.svg)

| Scan threads / copy threads | Time | Gain over 1 thread |
|---|---:|---:|
| 1 / 1 | 5.6 s | |
| 2 / 2 | 3.9 s | 1.5x |
| 4 / 4 | 2.7 s | 2.1x |
| 8 / 8 | 2.5 s | 2.3x |
| 32 / 8 (default) | **2.4 s** | **2.4x** |

### How to read these numbers

- **Threads account for a 2.4x gain** on this folder and this disk: from 5.6 s with one thread to 2.4 s with the default. The rest of the gap to Dolphin comes from a lower cost per file, which shows up even with a single thread.
- **The gap grows with the size of the tree.** With 2 thousand files GT Files is 2 to 3 times faster. With 123 thousand, more than 60 times.
- **Block cloning.** On Btrfs, when source and destination are on the same disk, both programs clone the blocks instead of rewriting the data. That is why the test was repeated with cloning turned off, and the result held: 3.4 s against 216.3 s.
- **The test was run on December 7, 2026 with version 4.0.42**, when the program was still called GHS Explorer. GT Files 0.0.1 is the same code under the new name, and the test was not repeated after the rename.
- **It is one machine, one disk and one file system**: an NVMe SSD with Btrfs and a warm read cache. On a slow disk, writing dominates the time and the gap tends to be smaller.

The [full test record](docs/benchmark/README.md) has the method, the time of every run, the screenshots, the raw data and the script to repeat it.

### Other programs

The same folder, copied and then deleted on December 9, 2026 with GT Files 0.0.4 and other programs (same disk, with cloning, median of 3 runs, every copy verified). The runs varied a lot that day (`cp` took from 1.6 to 3.0 s), so the ranges matter as much as the medians:

![Time to copy the folder: GT Files 2.09 s, cp 2.96 s, Nautilus 6.65 s, rsync 13.64 s, Dolphin 326.72 s](docs/benchmark/other-tools-0.0.4.svg)

![Time to delete the folder: rm 1.07 s, GT Files 1.48 s, Dolphin 1.54 s, Nautilus 6.15 s](docs/benchmark/delete-benchmark-0.0.4.svg)

| Program | Copy (median, range) | Delete (median, range) |
|---|---:|---:|
| **GT Files 0.0.4** | **2.09 s** (1.59 to 2.20) | 1.48 s (0.97 to 1.52) |
| `cp -a` / `rm -rf` (terminal commands) | 2.96 s (1.61 to 3.03) | **1.07 s** (1.04 to 1.41) |
| Nautilus 51.2 (GNOME Files) | 6.65 s (4.64 to 6.82) | 6.15 s (6.13 to 6.24) |
| `rsync -a` (does not clone, writes the data) | 13.64 s (13.58 to 15.30) | |
| Dolphin 26.08.3 | 326.72 s (250.82 to 360.33) | 1.54 s (1.18 to 1.71) |

GT Files had the best median copy time, but its range overlaps the one of `cp`: in its best run `cp` took the same time. On delete, `rm` was ahead of GT Files in the median and the GT Files range overlaps the one of Dolphin. The [benchmark record](docs/benchmark/README.md#gt-files-004-on-linux-december-9-2026) has every run.

On December 8, with version 0.0.3 on the same folder, GT Files had copied in 1.13 s and deleted in 0.87 s, ahead of `cp` and `rm` (1.42 s and 0.97 s). On December 9 every program was slower, `cp` and `rm` included, so the two days cannot be compared number by number. A direct test of the engine on December 9 gave 2.2 to 2.4 s to copy and 1.6 to 1.8 s to delete, against 3.1 s for `cp` and 1.4 to 1.8 s for `rm` in the same minutes. The December 8 series is kept below.

### On Windows

The Windows version (0.0.4) was measured on December 9, 2026 in a Windows Server 2025 virtual machine, copying and deleting 40,000 small files (313 MiB) that start on the virtual disk. The result depends a lot on where the copy is written, so there are two series, median of 3 runs each:

**Destination on the virtual disk (C:), the fast case:**

![Time to copy 40,000 small files on Windows: GT Files 4.92 s, robocopy 9.03 s, File Explorer 38.90 s](docs/benchmark/windows-copy.svg)

| Program | Copy | Delete |
|---|---:|---:|
| **GT Files 0.0.4** | **4.92 s** | **2.33 s** |
| `robocopy /MT:128` / `rd /s /q` | 9.03 s | 4.28 s |
| File Explorer (its copy and delete engine, no window) | 38.90 s | 6.60 s |

**Destination in a folder of the PC shared with the VM (Z:), the slow case:**

![Time to copy 40,000 small files to a shared folder: File Explorer 87.37 s, GT Files 93.43 s, robocopy from 97.83 s](docs/benchmark/windows-z-copy.svg)

![Time to delete 40,000 small files in a shared folder: rd 37.97 s, GT Files 38.03 s, File Explorer 516.38 s](docs/benchmark/windows-z-delete.svg)

| Program | Copy | Delete |
|---|---:|---:|
| **GT Files 0.0.4** | 93.43 s | **38.03 s** |
| File Explorer (its copy and delete engine, no window) | **87.37 s** | 516.38 s |
| `robocopy` (1 thread) / `rd /s /q` | 97.83 s | 37.97 s |
| `robocopy /MT:8`, `/MT:128`, `/MT:32` | 117.22 s, 123.60 s, 125.83 s | |

On the virtual disk GT Files copied 7.9 times faster than File Explorer and 1.8 times faster than the fastest `robocopy`. In the shared folder the folder itself sets the pace (every file goes through the VM sharing layer), so the programs end up close: File Explorer copied 6% faster than GT Files, GT Files and `rd` tied on delete, and File Explorer took 8.6 minutes to delete, 13.6 times longer. With four 2 GiB files all programs finish within 1.75 to 2.5 s on either disk. The numbers, the method and the limits are in the [benchmark record](docs/benchmark/README.md#gt-files-004-on-windows-december-9-2026).

#### Against RustyFiles (0.0.11, December 13, 2026)

[RustyFiles](https://github.com/gelenmedya/rustyfiles) is another file manager written in Rust, for Windows and macOS (its Linux version does not run yet). GT Files 0.0.11 and RustyFiles were measured on the three sets of files that RustyFiles' own README uses, in the same Windows Server 2025 virtual machine, copying within the virtual disk (C:) and then deleting the copy for good. Each program ran its own copy and delete engine, without the window, and the two took turns in each of the 3 runs:

![Time to copy and delete on Windows, GT Files 0.0.11 against RustyFiles: 10,000 small files copied in 1.24 s against 1.84 s, 150 media files in 1.08 s against 1.13 s, one 4.3 GB file in 2.13 s against 1.94 s](docs/benchmark/windows-vs-rustyfiles.svg)

| Files | Copy, GT Files | Copy, RustyFiles | Delete, GT Files | Delete, RustyFiles |
|---|---:|---:|---:|---:|
| 10,000 small files (40 MB) | **1.24 s** | 1.84 s | 0.34 s | **0.33 s** |
| 150 media files (3.3 GB) | **1.08 s** | 1.13 s | 0.21 s | **0.19 s** |
| One 4.3 GB file | 2.13 s | **1.94 s** | 0.30 s | **0.26 s** |

GT Files copied the small files 1.5 times faster, the two tied on the media files, and RustyFiles was 9% faster on the single large file and 10 to 40 ms faster on every delete. These numbers compare the two programs with each other, not with the ones in RustyFiles' README: there the copy went from one SSD to another and the delete sent the files to the Recycle Bin, which GT Files does not have. RustyFiles was built from its source code at commit c1114dd with the `x86_64-pc-windows-gnu` target, like GT Files; its official package is built with MSVC. Opening folders was not compared. The raw numbers are in [`docs/benchmark/dados/windows-0.0.11-rustyfiles.csv`](docs/benchmark/dados/windows-0.0.11-rustyfiles.csv).

### The December 8 series (version 0.0.3, Linux)


The same folder, copied and then deleted on December 8, 2026 with GT Files 0.0.3 and other programs (same disk, with cloning, median of 3 runs, every copy verified):

![Time to copy the folder: GT Files 1.13 s, cp 1.42 s, Nautilus 3.56 s, rsync 11.38 s, Dolphin 205.86 s](docs/benchmark/other-tools.svg)

![Time to delete the folder: GT Files 0.87 s, rm 0.97 s, Dolphin 1.15 s, Nautilus 3.44 s](docs/benchmark/delete-benchmark.svg)

| Program | Copy | Delete |
|---|---:|---:|
| **GT Files 0.0.3** | **1.13 s** | **0.87 s** |
| `cp -a` / `rm -rf` (terminal commands) | 1.42 s | 0.97 s |
| Nautilus 51.2 (GNOME Files) | 3.56 s | 3.44 s |
| `rsync -a` (does not clone, writes the data) | 11.38 s | |
| Dolphin 26.08.3 | 205.86 s | 1.15 s |

GT Files was the fastest of all the programs measured, in the copy and in the delete, with its window open and the progress on screen. With version 0.0.2 the `cp` command was still faster (1.6 s against 2.8 s); the [benchmark record](docs/benchmark/README.md#gt-files-003-against-other-programs-december-8-2026) explains what changed and how each program was timed.

## What else makes the copy fast

Besides threads, the copy uses what the Linux kernel offers: block cloning (`FICLONE`, on Btrfs, XFS and bcachefs), `copy_file_range` in 4 MiB chunks, sparse-file preservation and publishing without overwriting: a new file is written without a name (`O_TMPFILE`) and linked into the folder only when it is complete (`linkat`); replacing a file uses a temporary name and `renameat2`. A file only appears at the destination when it is complete.

## Features

- **Tabbed explorer**, editable address bar (`Ctrl+L`), folder tree, favorites, details pane with text preview and type-ahead search.
- **Virtualized list** that stays smooth with millions of items.
- **Copy, move and paste** compatible with Dolphin, Nautilus and Thunar, drag and drop, conflict resolution (replace, keep both, cancel) and **undo** with `Ctrl+Z`.
- **Advanced search** by name (wildcards, boolean, regex), content (literal, boolean, linear-time regex), dates and encoding, including inside DOCX, XLSX, PPTX and PDF files.
- **Drives and disks**: mount, unmount, eject and unlock LUKS volumes, with Polkit authentication.
- **Network**: discovery of computers on the local network and connection to SMB, SFTP, NFS, FTP and WebDAV.
- **Folder sharing** on the network through Samba, straight from the Properties window.
- **7-Zip**: extract and compress, with an optional password.
- **Administrator operations** when the folder requires them.
- **Theme**: light, dark or the system's, and navigation that adapts to the window width.
- **Language**: Portuguese or English, following the system by default.

The [manual](docs/MANUAL.md) explains every feature and has the shortcut table.

## Screenshots

| | |
|---|---|
| ![Explorer in the light theme](docs/images/02_explorador_claro.png) | ![Advanced search](docs/images/04_pesquisa_escuro.png) |
| ![Settings](docs/images/03_configuracoes_claro.png) | ![Properties of a drive](docs/images/07_propriedades_unidade.png) |
| ![Narrow window](docs/images/05_janela_estreita_claro.png) | ![About page](docs/images/06_sobre_escuro.png) |

## Build and run

Requirements: a recent stable Rust (2024 edition), `clang`, `lld` and OpenGL (Mesa). The interface does not depend on GTK or Qt.

```bash
git clone https://github.com/germanohs/gtfiles.git
```

```bash
cd gtfiles
```

```bash
cargo build --release
```

```bash
./target/release/GTFiles
```

- The `.cargo/config.toml` file builds with `target-cpu=native`: the binary is optimized for the processor of the machine that built it and may not run on older processors.
- Every `cargo build --release` increments the version number in `VERSION` and writes the date to `BUILD_DATE`. To build without generating a version, use `GT_NO_BUMP=1 cargo build --release`.
- On first run the program registers its icon and a shortcut in the application menu.
- The optional programs (udisks2, samba, 7zip, poppler and others) are listed in the [manual](docs/MANUAL.md#1-install-and-run).

To run the tests:

```bash
cargo test
```

### Windows

The Windows build is made from Linux, with the `x86_64-pc-windows-gnu` target and MinGW-w64 (`rustup target add x86_64-pc-windows-gnu`):

```bash
cargo build --release --target x86_64-pc-windows-gnu
```

The result is `target/x86_64-pc-windows-gnu/release/GTFiles.exe`, a single file with no installer. It was tested on Windows Server 2025; Windows 10 and 11 were not tested yet. The window is drawn with DirectX 12, so it also opens on machines without a video driver. On first run it creates a shortcut in the Start Menu.

## Documentation

- [User manual](docs/MANUAL.md) ([Português](docs/MANUAL.pt-BR.md))
- [Copy benchmark: method, numbers and how to reproduce](docs/benchmark/README.md) ([Português](docs/benchmark/README.pt-BR.md))

For those working on the code: the interface uses the `src/fluent/` kit (colors, metrics and components in the WinUI 3 style). The program's own components live in `src/fluent/extra.rs`. Code comments are in Portuguese. Interface strings are written in both languages at the point of use, with the `t!("português", "english")` and `tf!` macros of `src/i18n.rs`.

## License

[MIT](LICENSE). The Phosphor icon fonts, in `assets/fonts/`, have their own licenses (MIT and Apache 2.0), included in the same folder.
