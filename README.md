<p align="center"><img src="assets/icons/br.gt.Files-128.png" width="88" alt="GT Files"></p>

<h1 align="center">GT Files</h1>

<p align="center"><strong>A Rust file manager for Linux</strong></p>

**English** · [Português](README.pt-BR.md) · [v2.0.1](https://github.com/germanohs/gtfiles/releases/tag/v2.0.1) · [Manual](docs/MANUAL.md) · [Benchmarks](docs/benchmark/README.md) · [MIT](LICENSE)

GT Files runs on **Linux (Wayland)**. Browse folders in tabs, copy and delete files in parallel, and search the contents of thousands of files.

**Download GT Files 2.0.1** · [Linux x64](https://github.com/germanohs/gtfiles/releases/download/v2.0.1/GTFiles-2.0.1-linux-x86_64.tar.gz)

**New in 2.0.1** · Duplicate files and folders with a right-click or limit parallel copies with the Maquina DEV preset. [See changes](#what-changed-in-201)

![GT Files with three open tabs and the details pane](docs/images/01_explorador_escuro.png)

**On this page** · [Download](#download-201) · [What changed](#what-changed-in-201) · [Performance](#performance) · [Features](#features) · [Shortcuts](#keyboard-shortcuts) · [Requirements](#requirements) · [Build](#build-from-source)

## Download 2.0.1

To verify the download, put `SHA256SUMS` next to the archive and run `sha256sum --check --ignore-missing SHA256SUMS`. Then extract the package into a new folder.

| Platform | Download | After extraction |
|---|---|---|
| Linux x64 · Wayland · glibc 2.35+ | [GTFiles · tar.gz](https://github.com/germanohs/gtfiles/releases/download/v2.0.1/GTFiles-2.0.1-linux-x86_64.tar.gz) | Run `./GTFiles` |

[SHA-256](https://github.com/germanohs/gtfiles/releases/download/v2.0.1/SHA256SUMS) · [Release notes](https://github.com/germanohs/gtfiles/releases/tag/v2.0.1) · [Source code · ZIP](https://github.com/germanohs/gtfiles/releases/download/v2.0.1/GTFiles-2.0.1-source.zip)

The Linux package includes English and Portuguese manuals.

## What changed in 2.0.1

- **Duplicate** creates a copy beside each original in Explorer, the folder tree and search results. It leaves your clipboard intact. Use `Ctrl+Z` in Explorer to undo the batch.
- **[Maquina DEV](docs/MANUAL.md#maquina-dev)** limits concurrent copy and delete operations to leave resources available for builds.
- **Lists and search.** GT Files draws the first frame of large lists faster, responds sooner to the mouse wheel and sorts search results more efficiently. [Development benchmarks in Portuguese](docs/benchmark/estudos/usabilidade-desempenho-2026-12-26.md)
- **Platform.** Version 2.0.1 runs exclusively on Linux with Wayland. For X11, see the [earlier version](#x11).

### Upgrading from 0.0.20

- **New interface.** The windows, menus and dialogs were rebuilt with [Rune](https://github.com/anomalyco/rune). Settings still has the light and dark themes, the accent color and the language, and your preferences file keeps working.
- **Columns.** Drag a heading to move its column and a divider to change its width, in the file list and in the search results. From the keyboard, press `Tab` to reach the headings, use the arrows to choose one, `Enter` to sort and `Shift+F10` for the other options.
- **Sorting.** The first click puts the largest files, the most recent dates or the names from A to Z first.
- **Search results.** The location starts at the searched folder, and files with the same name keep the same order.
- **CPU and memory.** When opening a folder with 100,000 files on Linux, GT Files 2.0.0 used 600 ms of CPU time in the first three seconds, up from 350 ms in 0.0.20. Resident memory rose from 185 to 253 MiB. [Test details](docs/benchmark/README.md#startup-on-wayland)

## Performance

### Linux · Improvements in 0.0.15

| Operation | Before | After | Time saved |
|---|---:|---:|---:|
| Prepare 1,000 paths in one folder | 133.873 ms | 0.335 ms | 99.7% |
| Filter 100,000 names by `*.txt` | 3.395 ms | 0.654 ms | 80.7% |
| Sort 100,000 items by location | 44.797 ms | 20.257 ms | 54.8% |
| Build 199,999 result rows | 42.141 ms | 21.229 ms | 49.6% |

Medians of five runs on synthetic data on Linux, without the GUI and with optimizations for the local CPU. The comparison covers commit `c23c9a3` and the changes included in 0.0.15. Listing, copying and deleting files took about the same time as before. [Method and limits in Portuguese](docs/benchmark/estudos/revisao-2026-12-18.md) · [Raw measurements](docs/benchmark/estudos/revisao-2026-12-18.csv)

The next section compares **0.0.14** with other file managers.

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
- **File list** with the columns Name, Date modified, Type and Size. Click a heading to sort, drag it to move the column, and drag the dividers to resize. Folders come before files.
- **Details pane** on the right, with information about the selected item and a preview of text files.
- **Status bar** with the item count, total size, the selection and the time taken to read the folder.
- **History:** back, forward and up, also with the mouse side buttons.
- **Jump to an item by name:** type the start of the name while the list has focus.
- **Favorites:** pin any folder to the left pane.
- **Hidden files:** `Ctrl+H` shows or hides them.

### Copy, move and paste

- **System clipboard.** What you copy in Dolphin, Nautilus or Thunar can be pasted in GT Files, and the other way round.
- **Copy to… and Move to…** open a folder picker. **Paste into this folder** pastes into a folder without opening it.
- **Drag inside the window** onto a folder in the list, the left pane or the address bar. On the same drive a drag moves; between drives it copies. `Ctrl` forces a copy and `Shift` forces a move.
- **Drag to another app.** Drag a file out of the window and drop it on an editor, a browser or another folder. This also works from search results.
- **Receive files** dragged from another program.
- **Name conflicts.** Before starting, the app asks: replace, keep both or cancel.
- **Parallel copy.** First a full inventory of the source, then the copy with several files at once. A file only appears at the destination when it is complete.
- **Metadata.** The app preserves timestamps, permissions, user extended attributes and sparse files on supported file systems.
- **Block cloning** can speed up copies on supported Btrfs, XFS and bcachefs volumes on Linux.
- **Continuous writing on Linux** is optional. In [Settings → Performance](docs/MANUAL.md#9-operations-and-performance), you can start disk writes early and wait for data to sync for local files of 32 MiB or more.
- **Move between drives:** the source is only deleted after everything was copied without error.
- **Administrator access.** Polkit can request permission to copy, move and delete files in protected folders.

### Create, rename, delete and undo

- **New folder** (`Ctrl+Shift+N`) and **new empty file**.
- **Duplicate** in the right-click menu copies each file or folder next to the original. GT Files picks an unused name and leaves the clipboard intact.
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
- **Adjustable threads** from 1 to 64 for scanning and processing. Choose Default, HD/USB, [Maquina DEV](docs/MANUAL.md#maquina-dev) or NVMe max.

![Performance settings with the thread profiles](docs/images/08_desempenho_threads.png)

### Drives, network and sharing

- **This computer:** disks, partitions and USB drives, with used and free space.
- **Safely eject** a removable drive.
- **Mount and unmount**, including LUKS encrypted volumes. The password is never written to disk.
- **Network:** computers found on the local network and saved shortcuts.
- **Connect to a server** over SMB, SFTP, NFS, FTP or WebDAV. The app does not store passwords.
- **Share a folder** on the local network through Samba, with guest access and per-user permission.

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

- **Theme:** light, dark or the system's, with the accent color of your choice.
- **Language:** English, Portuguese or the system's.
- **Adaptive window:** the navigation collapses in medium and narrow windows.
- **Columns, row height and details pane** are configurable.
- **Window size.** The app restores the size on startup. On KDE Plasma, a KWin rule can remember the position.
- **No Save button:** every option applies immediately.

| Light theme | Narrow window |
|---|---|
| ![File browser in the light theme](docs/images/02_explorador_claro.png) | ![Narrow window with the navigation collapsed](docs/images/05_janela_estreita_claro.png) |

## Keyboard shortcuts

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

## Requirements

The Linux x86-64 package requires Wayland and glibc 2.35 or newer.

On Linux, some features use optional tools: `udisks2` to mount drives, `avahi` and `smbclient` for the network, `samba` to share, `7zip` to compress and `poppler` to search in PDF files. The [full list](docs/MANUAL.md#1-install-and-run) is in the manual.

### X11

On X11, use [GT Files 0.0.20](https://github.com/germanohs/gtfiles/releases/tag/v0.0.20).

## Build from source

On Linux, install stable Rust, Clang and LLD. The following commands preserve the release number.

Open a terminal in the root of the extracted [2.0.1 source archive](https://github.com/germanohs/gtfiles/releases/download/v2.0.1/GTFiles-2.0.1-source.zip).

```bash
cargo test --locked
GT_NO_BUMP=1 cargo build --release --locked
./target/release/GTFiles
```

Local builds use the host CPU instruction set. To build the distribution binary for generic x86-64 Linux, run the [build script](scripts/release/build.sh).

```bash
bash scripts/release/build.sh
```

## License

[MIT](LICENSE) · [Rune · MIT](https://github.com/anomalyco/rune/blob/592a9dfbd56a684ea8912e29e75b09eeeff8ecc9/LICENSE) · [IBM Plex Sans · OFL 1.1](vendor/kit-rune/assets/fonts/IBMPlexSans-LICENSE.txt) · [Inter · OFL 1.1](https://github.com/anomalyco/rune/blob/592a9dfbd56a684ea8912e29e75b09eeeff8ecc9/crates/rune-text-fonts/assets/Inter-LICENSE.txt) · [Phosphor Icons · MIT](vendor/kit-rune/assets/Phosphor-LICENSE.txt)
