<p align="center"><img src="assets/icons/br.gt.Files-128.png" width="88" alt="GT Files"></p>

<h1 align="center">GT Files</h1>

<p align="center"><strong>A Rust file manager for Windows, Linux and macOS</strong></p>

**English** · [Português](README.pt-BR.md) · [v0.0.14](https://github.com/germanohs/gtfiles/releases/tag/v0.0.14) · [Manual](docs/MANUAL.md) · [Benchmarks](docs/benchmark/README.md) · [MIT](LICENSE)

GT Files runs on **Windows, Linux (Wayland and X11) and macOS**. Browse folders in tabs, copy and delete files in parallel, and search the contents of thousands of files.

**[Download for macOS 12+ · Apple Silicon and Intel](https://github.com/germanohs/gtfiles/releases/download/v0.0.14/GTFiles-0.0.14-macos.2-universal.zip)** · [Preview 2](https://github.com/germanohs/gtfiles/releases/tag/v0.0.14-macos.2)

The universal app supports copy and paste with Finder and file cloning on APFS. See the [installation guide and known limitations](docs/macOS.md#english).

![Tabbed file browser in dark mode](docs/images/01_explorador_escuro.png)

**On this page:** [Download](#download-0014) · [Performance](#performance) · [Features](#features) · [Shortcuts](#keyboard-shortcuts) · [Platform support](#platform-support) · [Build](#build-from-source)

## Download 0.0.14

| Platform | Download | After extraction |
|---|---|---|
| Windows x64 | [GTFiles.exe · ZIP](https://github.com/germanohs/gtfiles/releases/download/v0.0.14/GTFiles-0.0.14-windows-x86_64.zip) | Run `GTFiles.exe` |
| Linux x64 | [GTFiles · tar.gz](https://github.com/germanohs/gtfiles/releases/download/v0.0.14/GTFiles-0.0.14-linux-x86_64.tar.gz) | Run `./GTFiles` |
| macOS 12+ · preview 2 | [GT Files.app · Universal ZIP](https://github.com/germanohs/gtfiles/releases/download/v0.0.14/GTFiles-0.0.14-macos.2-universal.zip) | Extract and see the [macOS guide](docs/macOS.md#english) |

[macOS source · ZIP](https://github.com/germanohs/gtfiles/archive/refs/tags/v0.0.14-macos.2.zip) · [macOS SHA-256](https://github.com/germanohs/gtfiles/releases/download/v0.0.14/SHA256SUMS-macos.2) · [macOS benchmarks · ZIP](https://github.com/germanohs/gtfiles/releases/download/v0.0.14/GTFiles-0.0.14-macos.2-benchmarks.zip)

[Windows and Linux source · ZIP](https://github.com/germanohs/gtfiles/releases/download/v0.0.14/GTFiles-0.0.14-source.zip) · [Windows and Linux SHA-256](https://github.com/germanohs/gtfiles/releases/download/v0.0.14/SHA256SUMS) · [Release notes](https://github.com/germanohs/gtfiles/releases/tag/v0.0.14)

Both Windows and Linux archives include the manual in English and Portuguese. The Windows executable is cross-compiled on Linux with MinGW-w64. The automated tests of 0.0.14 pass in a Windows Server 2025 virtual machine; the app window was not opened on Windows for this version.

## Performance

The times below are for version 0.0.14. In every chart, a shorter bar is better.

### macOS · GT Files and Finder

![Copying 1 GiB between APFS volumes with GT Files and Finder](docs/benchmark/v0.0.14/macos-preview2-en.svg)

**Preview 2 · Copying 1 GiB across APFS volumes.** In a macOS Sonoma 14.8.9 VM, GT Files recorded a median of **824.5 ms** and Finder **818.5 ms**. GT Files finished first in 2 of 6 rounds. [Raw timings](docs/benchmark/v0.0.14/macos-preview2.csv)

<details>
<summary>Preview 1 results</summary>

![GT Files and Finder copy times on the same APFS volume and across volumes](docs/benchmark/v0.0.14/macos-en.svg)

GT Files took **81% less time** to copy 10,000 files within one APFS volume and **19% less time** across volumes. For a 1 GiB file, GT Files had the lower median on the same volume. Across volumes, **Finder** won with 1,179 ms versus 3,448.5 ms.

Six rounds per scenario on an x86_64 VM running Sonoma 14.8.9. The second volume was an APFS image on the same virtual disk. Block cloning can speed up same-volume copies. [Method, ranges and raw data](docs/benchmark/README.md#macos--0014)

</details>

**Content search.** Both commands returned the same 100 paths from 10,000 text files. GT Files scanned the contents in **33.92 ms** and Spotlight queried its existing index in **120.34 ms**. [Search chart](docs/benchmark/v0.0.14/macos-search-en.svg)

### Windows: against File Explorer, robocopy and RustyFiles

![Copy and delete times on Windows: GT Files 0.0.14 and 0.0.13, RustyFiles, File Explorer and robocopy](docs/benchmark/v0.0.14/windows.svg)

| Copy on Windows | GT Files 0.0.14 | GT Files 0.0.13 | [RustyFiles](https://github.com/gelenmedya/rustyfiles) | File Explorer | `robocopy /MT:128` |
|---|---:|---:|---:|---:|---:|
| 10,000 small files (40 MB) | **1.16 s** | 1.22 s | 1.72 s | 9.15 s | 1.55 s |
| 150 media files (3.3 GB) | 0.32 s | 0.33 s | 0.46 s | 0.83 s | **0.31 s** |
| One 1.5 GB file | **0.33 s** | 0.47 s | **0.33 s** | 0.35 s | **0.33 s** |
| One 4.3 GB file | **0.93 s** | 1.77 s | 1.35 s | 1.38 s | 1.39 s |

- **Small files:** 7.9 times faster than File Explorer and 1.3 times faster than `robocopy` with 128 threads.
- **4.3 GB file:** about 1.5 times faster than File Explorer, `robocopy` and RustyFiles. Deleting that copy right afterwards takes about 1 ms, against 0.27 s to 0.30 s for the others.
- **Where it ties:** on the media files and the 1.5 GB file, GT Files, RustyFiles and `robocopy` are within 0.02 s of each other.

Windows Server 2025 virtual machine, copying within the same virtual disk and then deleting the copy for good. Each program ran without a window, in alternating order. File Explorer ran through its own copy engine (`IFileOperation`, which Copy and Paste call), with no prompts. Median of 5 runs, 9 for the two large files. RustyFiles was built from its source at commit c1114dd with the same MinGW-w64 target. Real disks, hard drives and USB sticks were not tested. [Delete times and raw data](docs/benchmark/README.md#windows--0014)

### Linux: against cp, rsync, Nautilus and Dolphin

![Copy and delete times for the Fontes folder on Linux: GT Files, cp, rsync, rm, Nautilus and Dolphin](docs/benchmark/v0.0.14/linux.svg)

| Fontes folder, 123,966 files (3.6 GB) | Copy | Delete |
|---|---:|---:|
| **GT Files 0.0.14** | **1.20 s** | **1.27 s** |
| `cp -a` / `rm -rf` | 1.54 s | 1.37 s |
| Nautilus | 3.53 s | 6.22 s |
| `rsync -a` | 8.77 s | |
| Dolphin | 247.95 s | 1.34 s |

- **Copy:** 1.3 times faster than `cp`, 2.9 times faster than Nautilus and 7.3 times faster than `rsync`. Dolphin took more than 4 minutes.
- **Delete:** 4.9 times faster than Nautilus. GT Files, Dolphin and `rm` are within 0.1 s of each other.

Intel Core i9-14900HX, Samsung 9100 PRO with Btrfs. Every program except `rsync` cloned the blocks instead of writing 3.6 GB. Warm read cache, median of 3 runs with the order changing every run, in a private session with a virtual KWin screen. Every copy was checked: byte by byte in the first run, by file count and size in the others. [Raw data](docs/benchmark/README.md#linux--0014)

The [benchmarks page](docs/benchmark/README.md) also has search times, the effect of the thread count, SSD tests and the series from earlier versions.

## Features

### Browse

- **Tabs.** Each tab is a folder. Open tabs are remembered when you close the app.
- **Address bar** with the path in clickable parts. `Ctrl+L` edits the full path. The field also accepts `smb://`, `\\server\folder`, `sftp://`, `nfs://`, `ftp://` and `dav://`.
- **Left pane** with the folder tree, favorites, the computer's drives and the network.
- **File list** with the columns Name, Date modified, Type and Size. Click a heading to sort. Folders come before files.
- **Details pane** on the right, with information about the selected item and a preview of text files.
- **Status bar** with the item count, total size, the selection and the time taken to read the folder.
- **History:** back, forward and up, also with the mouse side buttons.
- **Jump to an item by name:** type the start of the name while the list has focus.
- **Favorites:** pin any folder to the left pane.
- **Hidden files:** `Ctrl+H` shows or hides them.

### Copy, move and paste

- **System clipboard.** What you copy in Finder, Windows File Explorer, Dolphin, Nautilus or Thunar can be pasted in GT Files, and the other way round.
- **Copy to… and Move to…** open a folder picker. **Paste into this folder** pastes into a folder without opening it.
- **Drag inside the window** onto a folder in the list, the left pane or the address bar. On the same drive a drag moves; between drives it copies. `Ctrl` forces a copy and `Shift` forces a move.
- **Drag to another app.** Drag a file out of the window and drop it on an editor, a browser or another folder. It works on Windows, Wayland and X11, including from the search results.
- **Receive files** dragged from another program.
- **Name conflicts.** Before starting, the app asks: replace, keep both or cancel.
- **Parallel copy.** First a full inventory of the source, then the copy with several files at once. A file only appears at the destination when it is complete.
- **What is preserved:** dates, permissions, extended attributes and sparse files on Linux; dates, attributes and alternate data streams on Windows.
- **Block cloning** can speed up copies on the same APFS volume on macOS and on supported Btrfs, XFS and bcachefs volumes on Linux.
- **Large files on Windows:** from 1 GiB up, the copy skips the system cache.
- **Move between drives:** the source is only deleted after everything was copied without error.
- **Administrator access on Windows and Linux.** The system requests permission to copy, move, paste or delete in protected folders.

### Create, rename, delete and undo

- **New folder** (`Ctrl+Shift+N`) and **new empty file**.
- **Rename** with `F2`.
- **Delete** with `Delete`. Deleting is permanent, with no recycle bin, and always asks for confirmation.
- **Undo** with `Ctrl+Z`: rename, create, move and copy. Deletions cannot be undone.

### Find and search

![Advanced search with the matching text highlighted](docs/images/04_pesquisa_escuro.png)

- **Quick find** (`Ctrl+F`): filters the current folder by name as you type, with the option to include subfolders.
- **Advanced search** (`Ctrl+Shift+F`) by name, content and dates.
- **Name** in three modes: wildcards (`*.rs; *.toml`), Boolean (`report AND 2025`) or regular expression.
- **Content** in three modes: literal text, Boolean or regular expression. The regular expression runs in linear time and does not hang on malicious patterns.
- **Encoding:** Auto (UTF-8 → ISO-8859-1), UTF-8, ISO-8859-1, Windows-1252 or IBM850. Useful in projects that mix old and new files.
- **Inside documents:** DOCX, XLSX, PPTX and PDF.
- **Filters:** subfolders, match case, whole word, hidden files, and ranges for the modified, created and accessed dates.
- **Results** with the matching text highlighted. On each row you can open the file, open its folder with the file selected, copy the path or drag the file to your editor.
- **Export** the results, with the matching lines or only the list of paths.
- **Save a folder listing** as text, with everything in the folder and its subfolders.
- **Optional local index** (Linux): speeds up repeated literal-text searches in the same source tree.

### Track operations

- **Operations page** with every copy, move, delete and compression: percentage, files and bytes processed, speed, files per second and time remaining.
- **Several operations at once**, each with its own cancel button.
- **Issue list** with the files that could not be copied or deleted.
- **Adjustable threads** from 1 to 64 for the inventory and for the work, with three ready-made profiles: Default, HDD/USB and NVMe maximum.

![Performance settings with the thread profiles](docs/images/08_desempenho_threads.png)

### Drives, network and sharing

- **This computer:** disks, partitions and USB drives, with used and free space.
- **Safely eject** a removable drive. On macOS, use Finder.
- **Mount and unmount** (Linux), including LUKS encrypted volumes. The password is never written to disk. On Windows the system mounts drives itself.
- **Network:** computers found on the local network and saved shortcuts.
- **Connect to a server** over SMB on all three platforms and, on Linux, also SFTP, NFS, FTP and WebDAV. Passwords are not saved.
- **Share a folder** on the local network through Samba (Linux), with guest access and per-user permission.

### Compress and extract

- **Extract here** and **Extract to a folder named after the archive**.
- **Compress** to 7z, zip, tar, gz or xz, with a level from Store to Ultra, an optional password and encrypted file names. It uses 7-Zip, with all cores.

### Properties

- **File or folder:** location, size, size on disk, dates, permissions and owner. A folder's size is calculated in parallel and can be stopped.
- **Several items:** the totals of the selection.
- **Drive:** capacity, used and free space, file system and encryption.

### Terminal and Rust projects

- **Open the terminal** in the current folder with `Shift+F4`.
- **Cargo commands** in the context menu of folders with a `Cargo.toml`: build, run, check, test, clippy, clean and update, with live output in the terminal. You choose which ones appear.

### Appearance and settings

- **Theme:** light, dark or the system's.
- **Language:** English, Portuguese or the system's.
- **Adaptive window:** the navigation collapses in medium and narrow windows.
- **Columns, row height and details pane** are configurable.
- **Window position and size** are remembered.
- **No Save button:** every option applies immediately.

| Light theme | Narrow window |
|---|---|
| ![File browser in the light theme](docs/images/02_explorador_claro.png) | ![Narrow window with the navigation collapsed](docs/images/05_janela_estreita_claro.png) |

## Keyboard shortcuts

On Mac, use `⌘L` for the address bar, `⌘T` for a new tab, `⌘⇧F` for advanced search and `⌘⇧.` for hidden files. The table below lists Windows and Linux shortcuts.

| Shortcut | Action |
|---|---|
| `Enter` | open the selected item |
| `Backspace`, `Alt+↑` | parent folder |
| `Alt+←`, `Alt+→` | back and forward |
| `F5` | refresh |
| `Ctrl+L` | edit the address |
| `Ctrl+F`, `Ctrl+Shift+F` | quick find, advanced search |
| `Ctrl+T`, `Ctrl+W`, `Ctrl+Tab` | new tab, close tab, next tab |
| `Ctrl+C`, `Ctrl+X`, `Ctrl+V` | copy, cut, paste |
| `Ctrl+Shift+C` | copy the paths as text |
| `Ctrl+Z` | undo |
| `Ctrl+A` | select all |
| `Ctrl+Shift+N`, `F2`, `Delete` | new folder, rename, delete |
| `Alt+Enter` | properties |
| `Ctrl+H` | show or hide hidden files |
| `Shift+F4` | open the terminal in the current folder |
| `Ctrl+,` | settings |

The [manual](docs/MANUAL.md) explains each feature in detail, the optional tools and the known limits.

## Platform support

| Feature | Windows | Linux | macOS preview |
|---|---|---|---|
| Browse, copy, move, delete, search | yes | yes | yes |
| Compress and extract | 7-Zip | 7-Zip | 7-Zip (`7zz`) |
| Drag to another app | yes | yes (Wayland and X11) | use copy and paste |
| Large-file copy without the system cache | yes | not applicable | not applicable |
| Block cloning | no | Btrfs, XFS, bcachefs | APFS |
| Mount drives | automatic | yes, including LUKS | Finder |
| Connect to a server | SMB | SMB, SFTP, NFS, FTP and WebDAV | SMB via macOS |
| Share a folder through Samba | no | yes | no |
| Local search index | no | yes | no |

On Linux, some features use optional tools: `udisks2` to mount drives, `avahi` and `smbclient` for the network, `samba` to share, `7zip` to compress and `poppler` to search in PDF files. The [full list](docs/MANUAL.md#1-install-and-run) is in the manual.

### GT Files on macOS

![GT Files 0.0.14 running on macOS with tabs, folder tree and details pane](docs/images/09_macos.png)

The [universal app](https://github.com/germanohs/gtfiles/actions/runs/49448315070/job/152215154519) opened on Apple Silicon. [Native tests on Intel](https://github.com/germanohs/gtfiles/actions/runs/49448315070/job/152215154420) also passed. This preview uses an ad hoc signature and lacks Apple notarization. **File deletion is permanent.**

## What changed in 0.0.14

On macOS, preview 2 uses 8 MiB blocks to copy files of 1 GiB or larger across volumes when the destination supports uncached writes. Same-volume APFS cloning is unchanged.

On Windows, files of 1 GiB or more are now copied without the system cache, in 16 MiB blocks. A 4.3 GB file copies in 0.93 s instead of 1.77 s, and deleting the copy right afterwards takes about 1 ms instead of 0.27 s. Smaller files keep the previous path. The [release notes](https://github.com/germanohs/gtfiles/releases) have the full history.

## Build from source

For macOS, check out `v0.0.14-macos.2` and follow the [universal build instructions](docs/macOS.md#english).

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
