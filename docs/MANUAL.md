# GT Files manual

**English** | [Português](MANUAL.pt-BR.md)

This manual covers **GT Files 0.0.19** on Windows and Linux (Wayland and X11). For Apple Silicon and Intel, see the [macOS guide](https://github.com/germanohs/gtfiles/blob/v0.0.17/docs/macOS.md#english).

The interface is available in Portuguese and English. It follows the system language, and you can change it in Settings → Appearance → Language. This manual uses the labels of the English interface; the [Portuguese manual](MANUAL.pt-BR.md) uses the Portuguese ones.

## Contents

1. [Install and run](#1-install-and-run)
2. [The window](#2-the-window)
3. [Moving between folders](#3-moving-between-folders)
4. [Selecting items](#4-selecting-items)
5. [Copy, move and paste](#5-copy-move-and-paste)
6. [Create, rename and delete](#6-create-rename-and-delete)
7. [Undo](#7-undo)
8. [Quick search and advanced search](#8-quick-search-and-advanced-search)
9. [Operations and performance](#9-operations-and-performance)
10. [Drives, network and sharing](#10-drives-network-and-sharing)
11. [Compress and extract (7-Zip)](#11-compress-and-extract-7-zip)
12. [Properties](#12-properties)
13. [Terminal and cargo commands](#13-terminal-and-cargo-commands)
14. [Settings](#14-settings)
15. [Keyboard shortcuts](#15-keyboard-shortcuts)
16. [Program files](#16-program-files)
17. [Known limits](#17-known-limits)
18. [Google Drive backup](#18-google-drive-backup)

## 1. Install and run

Download and extract the [0.0.19 package](https://github.com/germanohs/gtfiles/releases/tag/v0.0.19). On Windows, open `GTFiles.exe`. On Linux, run `./GTFiles` in the extracted folder. To open a specific folder, run `./GTFiles ~/Documents`.

To build from source on Linux, install stable Rust, Clang, LLD and OpenGL development libraries. Run these commands in the source directory.

```bash
GT_NO_BUMP=1 cargo build --release --locked
./target/release/GTFiles
```

On Linux, the first run registers its own icon and a shortcut in the application menu. To install every icon size by hand:

```bash
./assets/install-desktop-icon.sh ./target/release/GTFiles
```

Optional programs, used only by the features listed:

| Feature | Package |
|---|---|
| Google Drive backup | `rclone` |
| Mount USB drives, disks and LUKS volumes | `udisks2`, `util-linux`, a Polkit agent |
| Find computers and shared folders on the network | `avahi`, `smbclient` |
| Connect to SMB, SFTP, NFS, FTP and WebDAV | `kio-fuse` (KDE) or `gvfs` (GNOME), `cifs-utils`, `sshfs` |
| Share a folder on the network | `samba` |
| Compress and extract | `7zip` or `p7zip` |
| Search inside PDF files | `poppler` (`pdftotext`) |
| Pick a folder or a file in a system dialog | `kdialog` or `zenity` |

Copying and pasting files between GT Files and other file managers (Dolphin, Nautilus, Thunar) works on Wayland with nothing extra installed. On X11, install `xclip`.

## 2. The window

On the left is the application navigation, with six pages.

- **Explorer**: the folders and the files.
- **Search**: the advanced search by name, content and dates.
- [**Google Drive**](#18-google-drive-backup) for backups and restores.
- **Operations**: the progress of copies, moves, deletions and compressions.
- **Settings** and **About**, at the bottom.

The navigation adapts to the window width: open with labels in wide windows, icons only in medium windows and hidden behind the menu button in narrow windows.

The Explorer page has these parts:

- **Tabs**, at the top. Each tab is a folder. Open tabs are remembered when the program closes.
- **Address bar**, with the path in clickable parts. Right-clicking it offers **Copy path** and **Edit address**.
- **Search box**, to the right of the address.
- **Command bar**: New folder, Cut, Copy, Paste, Rename, Delete, Compress and Properties. On the right are Advanced search, Also search in subfolders, Show hidden files, Details, Operations in progress and Settings.
- **Left pane**, with four groups: **Folder tree** (with Home, your home folder, and File system, the root), **Favorites**, **This computer** (disks and partitions) and **Network**. The arrow of each group expands or collapses it.
- **File list**, with the columns Name, Date modified, Type and Size. Click a column header to sort by it; click again to reverse. Folders always come before files.
- **Details pane**, on the right, with information about the selected item and a preview of text files. It appears in wide windows.
- **Status bar**, at the bottom, with the number of folders and files, the total size, the selection, the time taken to read the folder and the number of threads in use.

## 3. Moving between folders

- **Open** a folder or a file: double-click it or press `Enter`.
- **Back** and **forward**: `Alt+←` and `Alt+→`, the toolbar buttons or the side buttons of the mouse.
- **Parent folder**: `Alt+↑` or `Backspace`.
- **Refresh**: `F5`. The selection is kept.
- **Type an address**: click the current folder name or the empty space in the address bar, or press `Ctrl+L`. The entire path is selected. Besides local paths, the field accepts `smb://server/folder`, `\\server\folder`, `sftp://`, `nfs://`, `ftp://` and `dav://`.
- **Jump to an item by name**: with the list focused, type the beginning of the name. Repeating the same letter cycles through the items that start with it.
- **Tabs**: `Ctrl+T` opens a tab on the current folder, `Ctrl+W` closes the tab and `Ctrl+Tab` switches tabs. The context menu of a folder has **Open in new tab**.
- **Favorites**: the `+` button of the Favorites group pins the current folder. In the context menu of a folder, use **Add folder to favorites** or **Remove from favorites**.
- **Show the current folder in the tree**: the button of the Folder tree group.
- **Hidden files**: `Ctrl+H` shows or hides them.

If a folder no longer exists (it was deleted or the drive was removed), the program warns you and stays where it was.

## 4. Selecting items

| Action | How |
|---|---|
| Select one item | click |
| Add or remove an item from the selection | `Ctrl` + click |
| Select a range | `Shift` + click, or `Shift` + arrow keys |
| Select all | `Ctrl+A` |
| Move the selection | arrow keys, `Page Up`, `Page Down`, `Home`, `End` |
| Clear the selection | `Esc` |

## 5. Copy, move and paste

**Through the clipboard.** `Ctrl+C` copies, `Ctrl+X` cuts and `Ctrl+V` pastes into the current folder. In the context menu of a folder, **Paste into this folder** pastes into it without opening it. With a folder of the left pane focused, the same shortcuts act on it.

The clipboard is the system's: what is copied in Dolphin, Nautilus or Thunar can be pasted in GT Files, and the other way around.

**Choosing the destination.** In the context menu, **Copy to…** and **Move to…** open a folder picker.

**Send to another application.** Drag selected files by their names or icons across the window edge. In search results, drag the file path. On Linux, GT Files offers a copy through Wayland or X11. On Windows, the destination negotiates the action with the system. Use `Ctrl+Shift+C` to copy paths as text.

**Dragging.** Drag the selected items to a folder in the list, in the left pane or in the address bar. Within the same disk the drag moves; between different disks it copies. `Ctrl` forces a copy, `Shift` forces a move and `Esc` cancels. In Explorer, files dropped from another program are copied to the current folder. On the Google Drive page, they join the backup selection.

**When an item with the same name already exists.** The program asks before starting:

- **Replace** merges the folders and replaces the files with the same name. Anything else at the destination is kept.
- **Copy with another name**, or **Keep both** when moving, writes the item with a suffix in its name.
- **Cancel** does nothing.

**How the copy is done.** Every copy has two stages: first the full inventory of the source, then the parallel execution. On Btrfs, XFS and bcachefs disks the program uses block cloning (reflink), which copies without duplicating the data. Dates, permissions, user extended attributes and sparse files are preserved. A file only appears at the destination when it is complete.

**When moving between disks**, the source is only deleted after everything has been copied without errors.

**As administrator.** On Linux, Polkit asks for permission to copy, move, paste or delete items in protected folders. On Windows, User Account Control (UAC) can authorize copies and deletions.

## 6. Create, rename and delete

- **New folder**: `Ctrl+Shift+N` or the command bar button.
- **New empty file**: right-click an empty area of the list.
- **Rename**: `F2`. The renamed item stays selected.
- **Delete**: `Delete`.

Deletion is **permanent**: items do not go to the trash and cannot be recovered. The program always asks for confirmation first. Read-only files, symbolic links and files changed after the inventory are preserved and appear in the operation's list of issues.

## 7. Undo

`Ctrl+Z` undoes the last action among these:

- rename;
- create a folder or a file;
- move (the items go back to the source folder);
- copy (the copies created are deleted, with confirmation).

Undo acts only on the items of that operation. Deletions cannot be undone.

## 8. Quick search and advanced search

**Quick search.** `Ctrl+F` goes to the search box. It filters the current folder by name as you type. With **Also search in subfolders** turned on, the search walks the subfolders in parallel. `Esc` cancels a search in progress.

**Advanced search.** `Ctrl+Shift+F` or the Search page. Press `Enter` in any criteria field to search.

- **Name**, in three modes: wildcards (`*.rs; *.toml`, with `;` or `,` separating alternatives), boolean (`report AND 2025`, with the uppercase operators `AND`, `OR`, `NOT`, quoted phrases and parentheses) or regular expression.
- **Content**, in three modes: literal text, boolean or regular expression. The regular expression runs in linear time and does not hang on malicious patterns.
- **Encoding** of the text: Auto (UTF-8 → ISO-8859-1), the default, which reads each file as UTF-8 and falls back to Latin-1 (read as Windows-1252) when it is not valid UTF-8; or automatic, UTF-8, ISO-8859-1, Windows-1252 or IBM850 (DOS).
- **Options**: Subfolders, Match case, Whole word, Hidden files and DOCX/XLSX/PPTX/PDF (also searches inside those documents).
- **Dates and threads**: ranges for the modified, created and accessed dates, and the number of reading threads.

Binary files (images, videos, executables) are recognized and skipped in the content search.

In the results, the context menu of each row opens the file, opens its folder with the file already selected, or copies the path. **Export with lines…** writes the results with the matching lines and **Export paths…** writes only the list of files. A search keeps at most 1,000,000 results; above that the program warns that the result is partial.

**Saving the listing of a folder.** In the context menu, **Save list of folders and files…** writes to a text file everything that exists in the folder and its subfolders.

### Optional local index on Linux

In **Advanced search**, enable **Local index (literal text)** for repeated searches in source trees. Building the index can slow down the first search. Each subsequent search checks file metadata and reads candidate files to verify matches. Keep the UTF-8 option with Windows-1252 fallback for legacy ABL sources.

The index uses trigrams for ASCII terms of three bytes or more. Files over 1 MiB, documents and incompatible encodings use the normal reader. A root holds up to 150,000 entries. Identity checks use the device, inode, size and inode change time. Prefer direct scanning on network volumes or filesystems with coarse timestamps.

Bitmaps can reveal content fragments. They reside in the private directory `$XDG_CACHE_HOME/gtfiles-trigrams-v1` or `~/.cache/gtfiles-trigrams-v1`. To discard the index, close the program and remove only that cache directory. Clearing the checkbox switches to direct search while keeping the cache.

## 9. Operations and performance

The **Operations** page shows progress, file and byte counts, speed, files per second and estimated time remaining. After the scan, **Copy · 4 of 8 workers** means the queue can copy up to four files at once under a configured limit of eight. Several operations can run at the same time and you can cancel each one separately. **View details…** lists files that could not be copied or deleted.

**Settings → Performance (I/O threads)** has four settings, each from 1 to 64:

| Setting | What it does | Default |
|---|---|---|
| Copy: scanners | threads that take the inventory of the source | 32 |
| Copy: workers | maximum number of files copied at the same time | 8 |
| Delete: scanners | threads that take the inventory | 32 |
| Delete: workers | files deleted at the same time | 8 |

There are three presets:

- **Default**: 32 scanners and 8 workers.
- **HD/USB**: few threads, for mechanical disks and USB sticks, where too much concurrency gets in the way.
- **NVMe max**: scanners and workers at the limit of the processor.

On Linux, **Write mode** applies to new copies and to the copy stage of moves between drives.

- **Default (system cache)** uses the Linux cache and can report completion while the system is still writing. When copying a large file from another local volume to Btrfs, GT Files may ask Linux to start writing during the read without waiting for a final data sync.
- **Continuous writing** starts writing during reads and waits for data to sync before publishing each eligible file. This can shorten the time until data reaches the drive while increasing the time shown in the window. If the sync fails, GT Files keeps the source and the file it would have replaced.

Continuous writing applies to **files of 32 MiB or more** when both volumes use Btrfs, ext4, XFS or F2FS. Smaller files, block clones, renames, network shares and elevated operations keep their usual behavior. **Finishing writes…** means the last block has been delivered and files still need to be synced or published. See the [two-drive measurements in Portuguese](benchmark/estudos/io-2026-12-19.md).

Thread settings are upper bounds. New jobs share resources with active operations. Btrfs copies use up to four workers on the same volume or eight across volumes. Large sets of small files from another local volume may use up to five. Deletion uses up to two.

When copying a single file from another local volume to Btrfs with at least two worker slots available, GT Files can overlap reads and writes. For contiguous data ranges of at least 256 MiB, it uses two 2 MiB buffers and prefers performance cores during that stage. For ranges of at least 1 GiB, default mode can start writes early if the first block required disk access. See the [large file measurements in Portuguese](benchmark/estudos/arquivos-grandes-btrfs-2026-12-20.md).

When copying **two files of at least 256 MiB each** from another local volume to Btrfs, GT Files can use a reader per file if four slots are available. For **three or more files**, it uses the existing copy workers. With at least three workers, default mode can start writes early for ranges of **at least 32 MiB** if the first three files in the queue each meet that threshold and the largest is at most twice the size of the smallest. In both cases, early writes in default mode depend on evidence of disk access during the first read. The time to sync the data may decrease even if the time shown in the window barely changes. See the [64 MiB and 32 MiB comparison](benchmark/estudos/limite-32-mib-btrfs-2026-12-20.md) and the [parallel copy measurements](benchmark/estudos/lotes-grandes-btrfs-2026-12-20.md), both in Portuguese.

GT Files uses file count and size to estimate each worker's share of the copy. Files that account for a large share start first. As soon as a worker finishes a file, it picks up the next one, so a slow transfer keeps only one worker busy. The estimate only affects scheduling. Progress still counts actual file bytes.

On Linux, copies from a single source volume between known local file systems can use fewer workers for small batches. For a single destination folder, the queue uses up to eight workers, capped at the number of available logical CPUs. With multiple folders it can use up to two workers per logical CPU. Copies within the same Btrfs volume retain their separate four-worker limit. See the [copy queue measurements in Portuguese](benchmark/estudos/fila-copia-2026-12-19.md).

On hybrid Linux systems that expose `cpu_core`, GT Files prefers performance cores for parallel copies. Within a Btrfs volume, this applies to at least 4,096 files. Other copies between known local file systems qualify when all files come from one volume and total at least 32 MiB. This applies only to copy workers. Scanning and other operations keep their normal CPU affinity. If the topology is unavailable or the allowed CPU set is too small, workers keep their inherited affinity. To disable this preference run `GT_DISABLE_COPY_AFFINITY=1 ./GTFiles`.

The file [benchmark/README.md](benchmark/README.md) has measured copy and delete tests, compared with Dolphin, Nautilus, `cp`, `rsync` and `rm`.

## 10. Drives, network and sharing

**This computer.** The group lists the disks, the partitions and the USB drives, mounted or not. Click an unmounted drive to mount it. The context menu offers **Open**, **Open in new tab**, **Unmount**, **Safely eject** and **Properties**. Encrypted volumes (LUKS) ask for the password, which goes straight to `udisks` and is never written to disk. The button of the group refreshes the list.

**Network.** The group shows the computers found on the local network and the saved shortcuts. **Connect to server…** opens the connection form for SMB, SFTP, NFS, FTP and WebDAV, with server, folder, user, domain and port. Network shortcuts are remembered, but passwords are not stored.

**Sharing a folder.** In the **Properties** of a folder, the **Share** tab publishes the folder on the local network through Samba: share name, guest access and per-user permission. **Show Samba status** checks whether the service is installed and running, and **View addresses** shows the addresses by which other computers reach the folder.

## 11. Compress and extract (7-Zip)

In the context menu of an archive: **Extract here** and **Extract to a folder named after the file**.

**Compress…** opens a dialog with the archive name, the format (7z, zip, tar, gz or xz), the level (from Store to Ultra), an optional password and the option to also encrypt the file names. 7-Zip uses all cores.

## 12. Properties

`Alt+Enter` or **Properties** in the context menu.

- **File or folder**: location, size, space taken on disk, created, modified and accessed dates, permissions and owner. For folders, the size and the count of files and folders are computed in parallel, and the computation can be stopped. Symbolic links are not followed and are counted separately.
- **Several items**: the totals of the selection.
- **Drive**: capacity, used and free space, file system, device and encryption.

## 13. Terminal and cargo commands

`Shift+F4` opens the terminal in the current folder. The context menu of a folder has **Open in terminal** and, in folders with a `Cargo.toml`, the commands `cargo build`, `cargo build --release`, `cargo clean`, `cargo clean` followed by `build --release`, `cargo run`, `cargo run --release`, `cargo check`, `cargo test`, `cargo clippy` and `cargo update`, which run in the terminal with live output. In **Settings → Folder menu: terminal** you choose which items appear.

## 14. Settings

Every option takes effect immediately, with no Save button.

| Group | Options |
|---|---|
| Appearance | light, dark or system theme; language (Portuguese, English or the system's); row height of the list |
| Details pane | show or hide the pane on the right |
| Updates (Windows and Linux) | check GitHub for a newer version on startup; when one exists, the status bar links to its download page |
| File list columns | show or hide Date modified, Type and Size |
| Window | remember position and size; open through X11/XWayland |
| Performance (I/O threads) | copy and delete scanners and workers, presets, write mode on Linux and progress update interval |
| Search | also search in subfolders |
| Left pane when the app opens | which groups start open |
| Folder menu: terminal | which commands appear in the context menu |
| Configuration file | where the preferences are stored |

About the window position: on Wayland, applications cannot choose their own position. The size is stored by the program. For the position, on KDE Plasma the **Create rule** button creates a KWin window rule. The alternative is **Open via X11/XWayland**, which remembers the position but makes the text less sharp at fractional scaling.

## 15. Keyboard shortcuts

| Shortcut | Action |
|---|---|
| `Enter` | open the selected item |
| `Backspace`, `Alt+↑` | parent folder |
| `Alt+←`, `Alt+→` | back and forward |
| `F5` | refresh |
| `Ctrl+L` | edit the address |
| `Ctrl+F` | quick search |
| `Ctrl+Shift+F` | advanced search |
| `Ctrl+T`, `Ctrl+W` | new tab, close tab |
| `Ctrl+Tab`, `Ctrl+Shift+Tab` | next tab, previous tab |
| `Ctrl+Shift+C` | copy paths as text |
| `Ctrl+C`, `Ctrl+X`, `Ctrl+V` | copy, cut, paste |
| `Ctrl+Z` | undo |
| `Ctrl+A` | select all |
| `Ctrl+Shift+N` | new folder |
| `F2` | rename |
| `Delete` | delete (permanent, with confirmation) |
| `Alt+Enter` | properties |
| `Ctrl+H` | show or hide hidden files |
| `Shift+F4` | open the terminal in the current folder |
| `Ctrl+,` | settings |
| `Esc` | cancel the drag, the search or the selection |

The explorer shortcuts only act when the Explorer page is on screen and no dialog is open.

## 16. Program files

- **Preferences**: `GTFiles.conf`, in the same folder as the executable. In **Settings → Configuration file** you can choose the current folder or a folder you enter. If the executable's folder is not writable, `~/.config/gt-files/settings.json` is used. The `GT_CONFIG` environment variable points to another file.
- **Log of unexpected errors**: `~/.local/state/gt-files/last-error.log`.
- **Menu shortcut**: `~/.local/share/applications/br.gt.Files.desktop`.

Warning: `cargo clean` deletes the `target/` folder and, with it, any `GTFiles.conf` that sits next to the executable.

## 17. Known limits

- Deletion is always permanent. There is no trash.
- The interface is available in Portuguese and English only. Dates are always shown as day/month/year.
- In Explorer, files dragged from another program land in the current folder, even when dropped on a subfolder.
- On Wayland, remembering the window position depends on a KDE rule or on opening through X11.
- On Windows there is no Share tab (Samba sharing), and the optional programs that exist only on Linux are not used.

## 18. Google Drive backup


Open **Google Drive** in the sidebar. If you see only icons, open the menu in the upper left to show their names.

![Website upload and automatic backup options](images/10_google_drive.png)

### Upload on the website

Click **Open Drive**. In [Google Drive](https://drive.google.com/drive/my-drive), choose **New → Folder upload** or **File upload**. Select the items and follow the transfer in the browser. [Manual uploads](https://support.google.com/drive/answer/2424368?hl=en) work without rclone. Your GT Files selection is not automatically sent to the website. Scheduling, history and verification in GT Files apply to integrated backups.

### Set up automatic backup

Click **Set up your own connection** to use your own app’s sign-in quota. If you already have a Google desktop client JSON file, skip to step 5.

1. In [Google Cloud](https://console.cloud.google.com/projectcreate), create or choose your own project, for example **GTFiles**. Keep the same project selected throughout.
2. Open [Google Drive API](https://console.cloud.google.com/apis/library/drive.googleapis.com) and click **Enable**.
3. Under [Branding](https://console.cloud.google.com/auth/branding), click **Get started** if needed. Enter your app name and email. For a personal account, choose **External**. Under [Audience](https://console.cloud.google.com/auth/audience), add your email to the test user list if your project is in testing.
4. Under [Clients](https://console.cloud.google.com/auth/clients), click **Create OAuth client**, choose **Desktop app** and click **Create**. Download the JSON file and keep it outside your backup folders. See [Google's guide](https://developers.google.com/workspace/drive/api/quickstart/go#authorize_credentials_for_a_desktop_application).
5. In GT Files, drop the JSON file on the **Your own connection** screen or click **Choose JSON and connect…**. In your browser, check the app name, choose your account and grant access. Enter your password only on Google's page. GT Files saves the connection after verifying access.

![Guide for creating a desktop client and importing its JSON file](images/11_google_drive.png)

For external projects in testing, [Google limits Drive authorization to seven days](https://developers.google.com/identity/protocols/oauth2#expiration). For ongoing use, review Google's requirements and the publishing status under **Audience**.

### First backup

1. Click **Choose folder** or drag your files and folders onto the Drive page. Check the list.
2. Click **Back up now** and wait for **Backup verified**. Your copies are in **My Drive → GTFiles → Atual**.
3. To repeat the backup, expand **Scheduled backup**, choose the frequency and click **Schedule selection**. Signing in alone does not start uploads.

### If you see a 403 sign-in rate limit error

**Try shared sign-in** requests access under rclone's name. The [`rate_limit_exceeded` error](https://support.google.com/cloud/answer/9028764?hl=en) indicates that Google has limited new authorizations for that app. Even if the error appears only in your browser, return to GT Files and click **Open Drive** or **Set up your own connection**. GT Files ends the previous attempt and keeps your selection. You can retry shared sign-in later.

If the authorization page does not open, use **Reopen browser**. The wait ends after five minutes. **Cancel** stops the attempt without adding a new destination.

### Back up and restore

- In Explorer, select files or folders, right-click and choose **Back up to Google Drive…**. The selection stays in the list while you sign in. Click **Preview** to estimate the transfer and **Check free space** to see available storage.
- Each source has a path-based identifier under `GTFiles/Atual`. Subsequent runs copy new and changed files. Local deletions leave remote copies intact. Replaced versions live under `GTFiles/Historico`, grouped by run. They take up space until you remove them. Each date holds only the replaced files.
- Integrity checks run after transfer. Symbolic links are skipped. If the selection includes your rclone configuration, select data folders separately. Canceling can leave completed transfers in place. Run the backup again to finish.
- In **History and restore**, open a folder and click **Restore folder**, or click a file. Choose the destination. GT Files creates a new subfolder and verifies restored files. Test recovery before relying on the backup.
- **Scheduled backup → Schedule selection** saves one plan per user. The first run is one day, week or month later at the time of setup. An overdue job runs when the app reopens. No service runs after you quit. Use **Disable schedule** before changing the connection or sources.

### Advanced options and privacy

- For integrated backups, install [rclone](https://rclone.org/install/) and click **Refresh connections**. GT Files looks on your PATH and also in `~/.local/bin` on Linux. The integration was tested with version 1.76.1.
- **Advanced options** also lets you enter a desktop client ID and secret manually. Do not share or publish your JSON file. GT Files protects the original path of the imported file, including when its parent folder is selected. Keep any moved files and copies outside your backups.
- New connections request [drive.file](https://rclone.org/drive/#drive-file). Access depends on the client used to create the files. If you change clients or revoke access, previous backups may only be visible on the website. Use the same client to find them again.
- If you already use rclone, select an authorized `drive` connection or an [encrypted destination](https://rclone.org/crypt/) of type `crypt`. Check that it points to the right account and keep its key outside the backup. External connections retain their own permissions and settings.

On Linux, the connection created by GT Files is stored in `$XDG_CONFIG_HOME/gt-files/drive/rclone.conf` (normally `~/.config/gt-files/drive/rclone.conf`). The corresponding directories on Windows and macOS are `%APPDATA%/GTFiles/drive` and `~/Library/Application Support/GTFiles/drive`. The plan is stored alongside it in `schedule.json`. Protect this directory. The rclone configuration contains credentials and is separate from `GTFiles.conf`. **Disconnect** removes the local connection created by GT Files. Revoke access in your Google Account. Manage external remotes with `rclone config`.
