# GT Files manual

**English** | [Português](MANUAL.pt-BR.md)

This manual covers **GT Files 2.0.12** on Linux with Wayland.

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

## 1. Install and run

Download and extract the [2.0.12 package](https://github.com/germanohs/gtfiles/releases/download/v2.0.12/GTFiles-2.0.12-linux-x86_64.tar.gz). Run `./GTFiles` in the extracted folder. To open a specific folder, run `./GTFiles ~/Documents`.

On first launch, GT Files registers a menu entry in the System category. To update the menu without launching the app, run `bash assets/install-desktop-icon.sh` in the extracted directory. To install the launcher from the source tree, run `bash assets/install-desktop-icon.sh "/path/to/GTFiles"` in the project root. Use your main installation path to keep the menu pointing to it.

To build from source on Linux, install stable Rust, Clang and LLD. Run these commands in the source directory.

```bash
GT_NO_BUMP=1 cargo build --release --locked
./target/release/GTFiles
```

To try a local build and keep your existing application shortcut, use `GT_NO_BUMP=1 GT_NO_DESKTOP_INTEGRATION=1 cargo build --release --locked` in the development source tree.

On Linux, the first run registers its own icon and a shortcut in the application menu. To install every icon size by hand:

```bash
./assets/install-desktop-icon.sh ./target/release/GTFiles
```

Optional programs, used only by the features listed:

| Feature | Package |
|---|---|
| Mount USB drives, disks and LUKS volumes | `udisks2`, `util-linux`, a Polkit agent |
| Find computers and shared folders on the network | `avahi`, `smbclient` |
| Connect to SMB, SFTP, NFS, FTP and WebDAV | `kio-fuse` (KDE) or `gvfs` (GNOME), `cifs-utils`, `sshfs` |
| Share a folder on the network | `samba` |
| Compress and extract | `7zip` or `p7zip` |
| Search inside PDF files | `poppler` (`pdftotext`) |
| Pick a folder or a file in a system dialog | `kdialog` or `zenity` |

Copying and pasting files between GT Files and other file managers (Dolphin, Nautilus, Thunar) works with nothing extra installed.

## 2. The window

On the left is the application navigation, with five pages.

- **Explorer**: the folders and the files.
- **Search**: the advanced search by name, content and dates.
- **Operations**: the progress of copies, moves, deletions and compressions.
- **Settings** and **About**, at the bottom.

In wide windows, the menu button switches between labels and icons only. Medium and narrow windows show icons only.

The Explorer page has these parts:

- **Tabs**, at the top. Each tab is a folder. Open tabs are remembered when the program closes.
- **Address bar**, with the path in clickable parts. Right-clicking it offers **Copy path** and **Edit address**.
- **Search box**, to the right of the address. The controls to include subfolders and open Advanced search sit next to it.
- **Command bar**. Right-click an empty area of the bar or open **Settings → Command bar**. Choose from 20 buttons. Changes take effect immediately and are saved to your profile. The default selection has 14 commands. **Reorder buttons** lists visible buttons from left to right. Use the arrows to move one position or the arrows with a bar to move to the start or end. **Choose buttons** returns to the selection. **Reset order** keeps the current selection. **Restore defaults** resets both the selection and the order of the command bar. You can hide all buttons and use Settings to bring them back. Keyboard shortcuts keep working. In a narrow window, hover over an icon to see its action.
  - **Permissions** opens the permissions tab for the selection or for the current folder when nothing is selected.
  - **Extract to folder** uses 7-Zip when you select one archive. For example, `Project.v2.zip` extracts into `Project.v2/`. GT Files also recognizes compound extensions such as `.tar.gz` when naming the folder.
  - **Copy path** (`Ctrl+Shift+C`) copies the full path as text, including the file name and extension. With multiple items, you get one path per line in list order.
- **Left pane**, with four groups: **Folder tree** (with Home, your home folder, and File system, the root), **Favorites**, **This computer** (disks and partitions) and **Network**. The arrow of each group expands or collapses it.
- **File list**, with the columns Name, Date modified, Type and Size. Click a column header to sort by it; click again to reverse. The first click puts the largest first in Size, the most recent first in Date modified, and alphabetical order in Name and Type. Drag a header to move its column, and the divider between two headers to change the width; double-click a divider to restore the default widths. Right-click a header to do the same without dragging. From the keyboard, press `Tab` to reach the headers, use the arrows to choose one, `Enter` to sort and the Menu key or `Shift+F10` to move or resize it. Folders always come before files.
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
- **Reorder tabs** by dragging a tab to a new position. A marker shows where it will land. Press `Esc` to cancel. The arrows beside **+** move the active tab, as do `Ctrl+Shift+PageUp` (left) and `Ctrl+Shift+PageDown` (right).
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

**Duplicate in place.** Right-click a file, folder or selection and choose **Duplicate**. A copy of `report.txt` is named `report (2).txt`. If that name is taken, GT Files tries `(3)` and so on. The command leaves the clipboard unchanged and includes empty subfolders. In the folder tree and search results, each copy stays beside its original. In Explorer, press `Ctrl+Z` and confirm to remove the copies created by the batch.

**Choosing the destination.** In the context menu, **Copy to…** and **Move to…** open a folder picker.

**Send to another application.** Drag selected files by their names or icons across the window edge. In search results, drag the file's row. The destination receives the selection as a copy through Wayland. Use `Ctrl+Shift+C` to copy paths as text.

**Dragging.** Drag the selected items to a folder in the list, in the left pane or in the address bar. Within the same disk the drag moves; between different disks it copies. `Ctrl` forces a copy, `Shift` forces a move and `Esc` cancels. In Explorer, files dropped from another program are copied to the current folder.

**When an item with the same name already exists.** The program asks before starting:

- **Replace** merges the folders and replaces the files with the same name. Anything else at the destination is kept.
- **Copy with another name**, or **Keep both** when moving, writes the item with a suffix in its name.
- **Cancel** does nothing.

**How the copy is done.** Every copy has two stages: first the full inventory of the source, then the parallel execution. On Btrfs, XFS and bcachefs disks the program uses block cloning (reflink), which copies without duplicating the data. Dates, permissions, user extended attributes and sparse files are preserved. Symbolic links are recreated as links with the same target, and the items they point to are not copied. A file only appears at the destination when it is complete.

**When moving between disks**, the source is only deleted after everything has been copied without errors.

**As administrator.** Polkit asks for permission to copy, move, paste or delete items in protected folders.

## 6. Create, rename and delete

- **New folder**: `Ctrl+Shift+N` or the command bar button.
- **New empty file**: right-click an empty area of the list.
- **Rename**: `F2`. The renamed item stays selected.
- **Delete**: `Delete`.

Deletion is **permanent**: items do not go to the trash and cannot be recovered. The program always asks for confirmation first. Symbolic links and files changed after the inventory are preserved and appear in the operation's list of issues.

## 7. Undo

`Ctrl+Z` undoes the last action among these:

- rename;
- create a folder or a file;
- move (the items go back to the source folder);
- copy (the copies created are deleted, with confirmation).

When undoing a copy or duplication, check the paths before confirming. If the scan detects changes since the copy finished, GT Files preserves the batch and reports the issue in Operations. This check depends on the precision of the file system's metadata change time. Deletions cannot be undone. Saved history is for reference and Undo applies only to the current session.

## 8. Quick search and advanced search

**Quick search.** `Ctrl+F` goes to the search box. It filters the current folder by name as you type. With **Also search in subfolders** turned on, the search walks the subfolders in parallel. The **Location** column identifies the folder for each match, even in narrow windows. `Esc` cancels a search in progress.

**Advanced search.** `Ctrl+Shift+F` or the Search page. Press `Enter` in any criteria field to search.

- **Name**, in three modes: wildcards (`*.rs; *.toml`, with `;` or `,` separating alternatives), boolean (`report AND 2025`, with the uppercase operators `AND`, `OR`, `NOT`, quoted phrases and parentheses) or regular expression.
- **Content**, in three modes: literal text, boolean or regular expression. The regular expression runs in linear time and does not hang on malicious patterns.
- **Encoding** of the text: Auto (UTF-8 → ISO-8859-1), the default, which reads each file as UTF-8 and falls back to Latin-1 (read as Windows-1252) when it is not valid UTF-8; or automatic, UTF-8, ISO-8859-1, Windows-1252 or IBM850 (DOS).
- **Options**: Subfolders, Match case, Whole word, Hidden files and DOCX/XLSX/PPTX/PDF (also searches inside those documents).
- **Dates and threads**: ranges for the modified, created and accessed dates, and the number of reading threads.

Binary files (images, videos, executables) are recognized and skipped in the content search.

The results use the same columns as the Explorer list, with **Location** always shown, and the matching lines appear under each file. Sorting, moving and resizing work the same way; the order and widths apply to both lists, and each list keeps its own sorting. The export follows the order on screen.

Searches with a **Content** filter have no fixed result limit, even with name and date filters. Broad searches can use more memory. Click **Stop** to end the search and keep the results found so far. If **Content** is empty, advanced search keeps the limit of 1,000,000 results.

**Exit search** or choose another page from the sidebar to release the results and keep your search criteria. **Clear** also resets the criteria. To keep using the results, click **Show in Explorer**. Switching tabs discards the previews and runs the search again when you return. An export in progress keeps the data it needs until it finishes.

The total includes all matching lines. The preview shows up to 200 lines per file and up to 512 characters per line.

Use the context menu of a result to open the file, open its folder with the file selected, or copy its path. **Export with lines…** saves the paths and their previews. **Export paths…** saves only the file list.

**Saving the listing of a folder.** In the context menu, **Save list of folders and files…** writes to a text file everything that exists in the folder and its subfolders.

### Optional local index on Linux

By default, search reads files directly. When you enable indexing, GT Files stores the index in its own binary files.

In **Advanced search**, enable **Local index (literal text)** for repeated searches in source trees. Building the index can slow down the first search. Each subsequent search checks file metadata and reads candidate files to verify matches. Keep the UTF-8 option with Windows-1252 fallback for legacy ABL sources.

The index uses trigrams for ASCII terms of three bytes or more. Files over 1 MiB, documents and incompatible encodings use the normal reader. A root holds up to 150,000 entries. Identity checks use the device, inode, size and inode change time. Prefer direct scanning on network volumes or filesystems with coarse timestamps.

Bitmaps can reveal content fragments. They reside in the private directory `$XDG_CACHE_HOME/gtfiles-trigrams-v1` or `~/.cache/gtfiles-trigrams-v1`. To discard the index, close the program and remove only that cache directory. Clearing the checkbox switches to direct search while keeping the cache.

## 9. Operations and performance

**Operations → Session** shows active tasks first, followed by tasks with errors and finished tasks. The panel shows progress, counts, speed and estimated time remaining. After the scan, **Copy · 4 of 8 workers** means the queue can copy up to four files at once under a configured limit of eight. **View details…** lists issues. **Clear completed** removes finished tasks from this session and keeps their saved history.

### Search operation history

Open **Operations → History** or press `Ctrl+Shift+H`. You can also add **History** to the command bar. By default, GT Files saves a record when an operation finishes, including errors and cancellations. This covers copies, moves, deletions, duplicates, renames, new files and folders, permission changes, compression and extraction. Recording begins when you use a version with this feature.

- Enter words separated by spaces, such as `report KC3000`. Words can match different fields of the same record. Search ignores case and accents.
- Use **Filters** to combine operation type, outcome, search field, execution context (normal, administrator or undo), completion dates and minimum processed size in MiB. Dates include both days in local time. Sort by date, size, duration or average transfer rate.
- Click the arrow on a record to see timestamps, available metrics and paths. Use `Ctrl+F` to search within that operation. **Copy page** includes the current page of up to 25 fields. The button beside each field copies just its value.
- Each record includes selected items, the requested destination, created paths reported by the file engine and up to 200 error messages. A folder operation records the selected folder. File contents and recursive lists of every descendant are excluded.
- Turn off **Record history** to pause new records while keeping earlier entries available. The same option is in **Settings → Operation history**. **Remove record** and **Clear all history** ask for confirmation and leave your files in place. Clearing all history includes records outside the current filters. `F5` refreshes results, including changes from another window.

Separate threads handle recording and queries. Large batches use multiple threads to prepare paths for search. The window receives one page at a time.

### Performance

**Settings → Performance (I/O threads)** has four settings, each from 1 to 64:

| Setting | What it does | Default |
|---|---|---|
| Copy: scanners | threads that take the inventory of the source | 32 |
| Copy: workers | maximum number of files copied at the same time | 8 |
| Delete: scanners | threads that take the inventory | 32 |
| Delete: workers | files deleted at the same time | 8 |

Under **Presets**, the highlighted button matches the four current limits. If you change a value manually and no preset matches, none of the buttons is highlighted.

- **Default** uses 32 scanners and 8 workers for copying and deleting.
- **HD/USB** uses 4 scanners, 2 copy workers and 4 delete workers for mechanical drives and USB sticks.
- **Maquina DEV** reduces concurrency when you run a build while copying or deleting files.
- **NVMe max** sets the limits according to the processor's logical thread count.

### Maquina DEV

In wide windows, the status bar shows the preset matching all four limits or **Custom**.

Open **Settings → Performance → Presets** and click **Maquina DEV**. GT Files calculates the limits when you click the button. For both copying and deleting, it uses half the logical threads for scanning and a quarter for processing, up to 8 scanners and 4 workers. It rounds to an available value with a minimum of 1. A machine with 8 threads gets 4 scanners and 2 workers. With 16 or more logical threads, as on a Core i9-14900HX, the limits are 8 and 4.

GT Files saves all four values for future operations. The search settings, write mode and progress interval stay the same. The preset may save CPU time while taking longer to finish a copy. Click **Default** to restore the original limits.

### Write mode

On Linux, **Write mode** applies to new copies and to the copy stage of moves between drives.

- **Default (system cache)** uses the Linux cache and can report completion while the system is still writing. When copying a large file from another local volume to Btrfs, GT Files may ask Linux to start writing during the read without waiting for a final data sync.
- **Continuous writing** starts writing during reads and waits for data to sync before publishing each eligible file. This can shorten the time until data reaches the drive while increasing the time shown in the window. If the sync fails, GT Files keeps the source and the file it would have replaced.

Continuous writing applies to **files of 32 MiB or more** when both volumes use Btrfs, ext4, XFS or F2FS. Smaller files, block clones, renames, network shares and elevated operations keep their usual behavior. **Finishing writes…** means the last block has been delivered and files still need to be synced or published. See the [two-drive measurements in Portuguese](https://github.com/germanohs/gtfiles/blob/v2.0.1/docs/benchmark/estudos/io-2026-12-19.md).

Thread settings are upper bounds. New jobs share resources with active operations. Btrfs copies use up to four workers on the same volume or eight across volumes. Large sets of small files from another local volume may use up to five. Deletion uses up to two.

When copying a single file from another local volume to Btrfs with at least two worker slots available, GT Files can overlap reads and writes. For contiguous data ranges of at least 256 MiB, it uses two 2 MiB buffers and prefers performance cores during that stage. For ranges of at least 1 GiB, default mode can start writes early if the first block required disk access. See the [large file measurements in Portuguese](https://github.com/germanohs/gtfiles/blob/v2.0.1/docs/benchmark/estudos/arquivos-grandes-btrfs-2026-12-20.md).

When copying **two files of at least 256 MiB each** from another local volume to Btrfs, GT Files can use a reader per file if four slots are available. For **three or more files**, it uses the existing copy workers. With at least three workers, default mode can start writes early for ranges of **at least 32 MiB** if the first three files in the queue each meet that threshold and the largest is at most twice the size of the smallest. In both cases, early writes in default mode depend on evidence of disk access during the first read. The time to sync the data may decrease even if the time shown in the window barely changes. See the [64 MiB and 32 MiB comparison](https://github.com/germanohs/gtfiles/blob/v2.0.1/docs/benchmark/estudos/limite-32-mib-btrfs-2026-12-20.md) and the [parallel copy measurements](https://github.com/germanohs/gtfiles/blob/v2.0.1/docs/benchmark/estudos/lotes-grandes-btrfs-2026-12-20.md), both in Portuguese.

GT Files uses file count and size to estimate each worker's share of the copy. Files that account for a large share start first. As soon as a worker finishes a file, it picks up the next one, so a slow transfer keeps only one worker busy. The estimate only affects scheduling. Progress still counts actual file bytes.

On Linux, copies from a single source volume between known local file systems can use fewer workers for small batches. For a single destination folder, the queue uses up to eight workers, capped at the number of available logical CPUs. With multiple folders it can use up to two workers per logical CPU. Copies within the same Btrfs volume retain their separate four-worker limit. See the [copy queue measurements in Portuguese](https://github.com/germanohs/gtfiles/blob/v2.0.1/docs/benchmark/estudos/fila-copia-2026-12-19.md).

On hybrid Linux systems that expose `cpu_core`, GT Files can prefer performance cores for parallel copies, preparing many folders and deleting large batches with few workers. This preference respects the allowed CPU set. To disable it, run `GT_DISABLE_COPY_AFFINITY=1 ./GTFiles`.

[Linux benchmarks](benchmark/README.md) · [Earlier comparisons](https://github.com/germanohs/gtfiles/blob/v2.0.1/docs/benchmark/README.md)

## 10. Drives, network and sharing

**This computer.** The group lists the disks, the partitions and the USB drives, mounted or not. Click an unmounted drive to mount it. The context menu offers **Open**, **Open in new tab**, **Unmount**, **Safely eject** and **Properties**. Encrypted volumes (LUKS) ask for the password, which goes straight to `udisks` and is never written to disk. The button of the group refreshes the list.

**Network.** The group shows the computers found on the local network and the saved shortcuts. **Connect to server…** opens the connection form for SMB, SFTP, NFS, FTP and WebDAV, with server, folder, user, domain and port. Network shortcuts are remembered, but passwords are not stored.

**SMB, WebDAV and FTP copies on KDE.** Some servers do not support Linux timestamps or permissions. With KIO-FUSE, a copy may use the server's timestamp and allow access only to its owner. GT Files checks the size and permissions reported by the mount before publishing the file. If a cross-volume move cannot preserve the metadata, the original stays in place.

**Sharing a folder.** In the **Properties** of a folder, the **Share** tab publishes the folder on the local network through Samba: share name, guest access and per-user permission. **Show Samba status** checks whether the service is installed and running, and **View addresses** shows the addresses by which other computers reach the folder.

## 11. Compress and extract (7-Zip)

In the context menu of an archive: **Extract here** and **Extract to a folder named after the file**.

**Compress…** opens a dialog with the archive name, the format (7z, zip, tar, gz or xz), the level (from Store to Ultra), an optional password and the option to also encrypt the file names. 7-Zip uses all cores.

## 12. Properties

`Alt+Enter` or **Properties** in the context menu.

- **File or folder**: location, size, space taken on disk, created, modified and accessed dates, permissions and owner. For folders, the size and the count of files and folders are computed in parallel, and the computation can be stopped. Symbolic links are not followed and are counted separately.
- **Several items**: the totals of the selection.
- **Drive**: capacity, used and free space, file system, device and encryption.

### File and folder permissions

Select one or more items, right-click and choose **Permissions…**. You can also press `Alt+Enter` and open the **Permissions** tab in **Properties**. To edit the current folder, right-click an empty part of the list and choose **Folder permissions…**.

The **User**, **Group** and **Others** rows refer to each item's owner, its group and everyone else. Choose **Read**, **Write** and **Execute**, or **Enter** for folders. The editor changes access permissions and keeps the current owner and group.

When permissions differ, a dash in a box preserves each item's setting. Click to cycle through grant, remove and keep. To set all nine permissions for the active type, enter three digits from `0` to `7` in **Octal mode** or choose a preset.

| Preset | Folders | Files |
|---|---|---|
| Private | `700` | `600` |
| Group | `770` | `660` |
| Public read | `755` | `644` |

**Include subfolders and files** starts unchecked. When you enable it, configure **Folders** and **Files** separately. For example, to let the group enter folders and read documents, use `750` for **Folders** and `640` for **Files**. Leave the dashes in place for a type you want to keep unchanged.

Check the scope in **Review changes** before choosing **Apply**. The job runs on multiple background threads using the scan and worker limits configured for copying. The operations panel shows progress and errors. **Cancel** stops the remaining work. Changes already applied stay in effect and cannot be undone with `Ctrl+Z`.

GT Files uses the privileges of the current session. It skips symbolic links and special files. Hard links to the same file share permissions.

## 13. Terminal and cargo commands

`Shift+F4` opens the terminal in the current folder. The context menu of a folder has **Open in terminal** and, in folders with a `Cargo.toml`, the commands `cargo build`, `cargo build --release`, `cargo clean`, `cargo clean` followed by `build --release`, `cargo run`, `cargo run --release`, `cargo check`, `cargo test`, `cargo clippy` and `cargo update`, which run in the terminal with live output. In **Settings → Folder menu: terminal** you choose which items appear.

## 14. Settings

Every option takes effect immediately, with no Save button.

| Group | Options |
|---|---|
| Appearance | light, dark or system theme; accent color; language (Portuguese, English or the system's); row height of the list |
| Details pane | show or hide the pane on the right |
| Updates (Linux x86-64) | check GitHub for a newer version on startup; when one exists, the status bar links to its download page |
| File list columns | show or hide Date modified, Type and Size; order and width change in the list itself |
| Window | remember size and position |
| Performance (I/O threads) | copy and delete scanners and workers, presets, write mode on Linux and progress update interval |
| Search | also search in subfolders |
| Left pane when the app opens | which groups start open |
| Folder menu: terminal | which commands appear in the context menu |
| Configuration file | where the preferences are stored |

GT Files remembers the window size. On Wayland, the compositor determines window placement. On KDE Plasma, **Create rule** lets KWin restore the position.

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
| `Ctrl+Shift+PageUp`, `Ctrl+Shift+PageDown` | move the active tab left or right |
| `Ctrl+Shift+C` | copy paths as text |
| `Ctrl+Shift+H` | search operation history |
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

In the settings file, `ToolbarCommands` lists the visible buttons. Omitting the key applies the defaults. An empty list hides every button. `ToolbarOrder` saves the order, including hidden buttons. Omitting it preserves the original order. `RecordHistory` controls recording of new operations. All three options are available in Settings.

- **Preferences**: `GTFiles.conf`, in the same folder as the executable. In **Settings → Configuration file** you can choose the current folder or a folder you enter. If the executable's folder is not writable, `~/.config/gt-files/settings.json` is used. The `GT_CONFIG` environment variable points to another file.
- **Operation history**. In **Settings → Operation history**, select **Choose folder** or enter an absolute path. **Use default** restores the executable folder. Click **Apply**. This window switches to the new location and shows its full path. If the program folder is read-only, the default falls back to `$XDG_STATE_HOME/gt-files/history/` or `~/.local/state/gt-files/history/`.
- Each profile has its own SQLite database in the private `Historico` subfolder. If the destination has no database for this profile, GT Files copies the current history, including previous versions’ history on first use of the default. Existing databases open without merging. The original stays in its previous location.
- **Days to keep** accepts `0` (default) to keep everything or a positive integer. On apply, at startup and hourly, GT Files deletes active history entries older than the specified number of 24-hour days since completion. This continues while recording is paused. The files involved in operations and databases in other folders are unaffected.
- **Log of unexpected errors**: `~/.local/state/gt-files/last-error.log`.
- **Menu shortcut**: `~/.local/share/applications/br.gt.Files.desktop`.

Warning: `cargo clean` deletes the `target/` folder and, with it, any `GTFiles.conf` that sits next to the executable.

## 17. Known limits

- Deletion is always permanent. There is no trash.
- The interface is available in Portuguese and English only. Dates are always shown as day/month/year.
- In Explorer, files dragged from another program land in the current folder, even when dropped on a subfolder.
- On Linux, the program needs a Wayland session; it does not open on X11.
- On Wayland, remembering the window position depends on a KDE rule.
