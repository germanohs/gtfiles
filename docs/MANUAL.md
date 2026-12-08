# GT Files manual

**English** | [Português](MANUAL.pt-BR.md)

GT Files is a file manager for Linux (Wayland and X11) written in Rust. It uses all the CPU cores to list, search, copy and delete, and it has the Windows 11 look and feel (WinUI 3), with a light and a dark theme.

This manual describes version 0.0.1.

The interface is available in Portuguese and English. It follows the system language, and you can change it in Settings → Appearance → Language. This manual shows each label as it appears in the Portuguese interface, followed by its meaning in English the first time it is mentioned; in the English interface the wording may differ slightly.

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

The program is built from source. You need Rust (2024 edition), `clang` and `lld` installed.

```bash
cargo build --release
```

```bash
./target/release/GTFiles
```

To open straight into a folder, pass its path: `./target/release/GTFiles ~/Documents`.

On first run the program registers its own icon and a shortcut in the application menu. To install every icon size by hand:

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
| Drag files to another program | `ripdrag` or `dragon-drop` |

Copying and pasting files between GT Files and other file managers (Dolphin, Nautilus, Thunar) works on Wayland with nothing extra installed. On X11, install `xclip`.

## 2. The window

On the left is the application navigation, with five pages:

- **Explorador** (Explorer): the folders and the files.
- **Pesquisa** (Search): the advanced search by name, content and dates.
- **Operações** (Operations): the progress of copies, moves, deletions and compressions.
- **Configurações** (Settings) and **Sobre** (About), at the bottom.

The navigation adapts to the window width: open with labels in wide windows, icons only in medium windows and hidden behind the menu button in narrow windows.

The Explorer page has these parts:

- **Tabs**, at the top. Each tab is a folder. Open tabs are remembered when the program closes.
- **Address bar**, with the path in clickable parts. Right-clicking it offers **Copiar caminho** (Copy path) and **Editar endereço** (Edit address).
- **Search box**, to the right of the address.
- **Command bar**: Nova pasta (New folder), Recortar (Cut), Copiar (Copy), Colar (Paste), Renomear (Rename), Excluir (Delete), Compactar (Compress) and Propriedades (Properties). On the right are Pesquisa avançada (Advanced search), Pesquisar também nas subpastas (Also search in subfolders), Mostrar ocultos (Show hidden), Detalhes (Details), Operações em andamento (Operations in progress) and Preferências (Preferences).
- **Left pane**, with four groups: **Árvore de pastas** (Folder tree, with Início, your home folder, and Sistema de arquivos, the file system root), **Favoritos** (Favorites), **Este computador** (This computer: disks and partitions) and **Rede** (Network). The arrow of each group expands or collapses it.
- **File list**, with the columns Nome (Name), Modificado em (Modified), Tipo (Type) and Tamanho (Size). Click a column header to sort by it; click again to reverse. Folders always come before files.
- **Details pane**, on the right, with information about the selected item and a preview of text files. It appears in wide windows.
- **Status bar**, at the bottom, with the number of folders and files, the total size, the selection, the time taken to read the folder and the number of threads in use.

## 3. Moving between folders

- **Open** a folder or a file: double-click it or press `Enter`.
- **Back** and **forward**: `Alt+←` and `Alt+→`, the toolbar buttons or the side buttons of the mouse.
- **Parent folder**: `Alt+↑` or `Backspace`.
- **Refresh**: `F5`. The selection is kept.
- **Type an address**: `Ctrl+L`. Besides local paths, the field accepts `smb://server/folder`, `\\server\folder`, `sftp://`, `nfs://`, `ftp://` and `dav://`.
- **Jump to an item by name**: with the list focused, type the beginning of the name. Repeating the same letter cycles through the items that start with it.
- **Tabs**: `Ctrl+T` opens a tab on the current folder, `Ctrl+W` closes the tab and `Ctrl+Tab` switches tabs. The context menu of a folder has **Abrir em nova aba** (Open in new tab).
- **Favorites**: the `+` button of the Favoritos group pins the current folder. In the context menu of a folder, use **Favoritar pasta** (Add folder to favorites) or **Remover dos favoritos** (Remove from favorites).
- **Show the current folder in the tree**: the button of the Árvore de pastas group.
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

**Through the clipboard.** `Ctrl+C` copies, `Ctrl+X` cuts and `Ctrl+V` pastes into the current folder. In the context menu of a folder, **Colar dentro desta pasta** (Paste inside this folder) pastes into it without opening it. With a folder of the left pane focused, the same shortcuts act on it.

The clipboard is the system's: what is copied in Dolphin, Nautilus or Thunar can be pasted in GT Files, and the other way around.

**Choosing the destination.** In the context menu, **Copiar para…** (Copy to…) and **Mover para…** (Move to…) open a folder picker.

**Dragging.** Drag the selected items to a folder in the list, in the left pane or in the address bar. Within the same disk the drag moves; between different disks it copies. `Ctrl` forces a copy, `Shift` forces a move and `Esc` cancels. Files dragged from another program into the window are copied to the current folder. To take files to another program, use **Arrastar para outro programa…** (Drag to another program…) in the context menu.

**When an item with the same name already exists.** The program asks before starting:

- **Substituir** (Replace) merges the folders and replaces the files with the same name. Anything else at the destination is kept.
- **Copiar com outro nome** (Copy with another name), or **Manter os dois** (Keep both) when moving, writes the item with a suffix in its name.
- **Cancelar** (Cancel) does nothing.

**How the copy is done.** Every copy has two stages: first the full inventory of the source, then the parallel execution. On Btrfs, XFS and bcachefs disks the program uses block cloning (reflink), which copies without duplicating the data. Dates, permissions, user extended attributes and sparse files are preserved. A file only appears at the destination when it is complete.

**When moving between disks**, the source is only deleted after everything has been copied without errors.

**As administrator.** In folders where your user cannot write, the context menu offers **Copiar para…**, **Mover para…**, **Colar aqui** (Paste here) and **Excluir…** (Delete…) as administrator. The system asks for the password through the Polkit dialog.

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

**Quick search.** `Ctrl+F` goes to the search box. It filters the current folder by name as you type. With **Pesquisar também nas subpastas** turned on, the search walks the subfolders in parallel. `Esc` cancels a search in progress.

**Advanced search.** `Ctrl+Shift+F` or the Pesquisa page. The criteria can be combined:

- **Nome** (Name), in three modes: wildcards (`*.rs; *.toml`, with `;` or `,` separating alternatives), boolean (`report AND 2025`, with `AND`, `OR`, `NOT`, quoted phrases and parentheses) or regular expression.
- **Conteúdo** (Content), in three modes: literal text, boolean or regular expression. The regular expression runs in linear time and does not hang on malicious patterns.
- **Codificação** (Encoding) of the text: automatic, UTF-8, ISO-8859-1, Windows-1252 or IBM850 (DOS).
- **Options**: Subpastas (Subfolders), Diferenciar maiúsculas (Match case), Palavra inteira (Whole word), Ocultos (Hidden) and DOCX/XLSX/PPTX/PDF (also searches inside those documents).
- **Dates and threads**: ranges for the modified, created and accessed dates, and the number of reading threads.

Binary files (images, videos, executables) are recognized and skipped in the content search.

In the results, the context menu of each row opens the file, opens its folder with the file already selected, or copies the path. **Exportar com linhas…** (Export with lines…) writes the results with the matching lines and **Exportar caminhos…** (Export paths…) writes only the list of files. A search keeps at most 1,000,000 results; above that the program warns that the result is partial.

**Saving the listing of a folder.** In the context menu, **Salvar lista de pastas e arquivos…** (Save list of folders and files…) writes to a text file everything that exists in the folder and its subfolders.

## 9. Operations and performance

The **Operações** page shows each operation, in progress or finished, with the percentage, the files and bytes already processed, the speed, the files per second, the estimated remaining time and the threads in use. Several operations can run at the same time, and each one can be cancelled. If there are issues (files that could not be copied or deleted), **Ver detalhes…** (See details…) lists each one.

**Configurações → Desempenho (threads de E/S)** (Settings → Performance, I/O threads) has four settings, each from 1 to 64:

| Setting | What it does | Default |
|---|---|---|
| Cópia: scanners (Copy: scanners) | threads that take the inventory of the source | 32 |
| Cópia: workers (Copy: workers) | files copied at the same time | 8 |
| Exclusão: scanners (Delete: scanners) | threads that take the inventory | 32 |
| Exclusão: workers (Delete: workers) | files deleted at the same time | 8 |

There are three ready-made profiles:

- **Padrão** (Default): 32 scanners and 8 workers.
- **HD/USB**: few threads, for mechanical disks and USB sticks, where too much concurrency gets in the way.
- **NVMe máximo** (NVMe maximum): scanners and workers at the limit of the processor.

On Btrfs disks the program caps the workers on its own (8 for copying and 4 for deleting), because on that file system more threads make the operation slower.

The file [benchmark/README.md](benchmark/README.md) has a measured copy test, compared with Dolphin.

## 10. Drives, network and sharing

**Este computador.** The group lists the disks, the partitions and the USB drives, mounted or not. Click an unmounted drive to mount it. The context menu offers **Abrir** (Open), **Abrir em nova aba**, **Desmontar** (Unmount), **Ejetar com segurança** (Eject safely) and **Propriedades**. Encrypted volumes (LUKS) ask for the password, which goes straight to `udisks` and is never written to disk. The button of the group refreshes the list.

**Rede.** The group shows the computers found on the local network and the saved shortcuts. **Conectar a servidor…** (Connect to server…) opens the connection form for SMB, SFTP, NFS, FTP and WebDAV, with server, folder, user, domain and port. Network shortcuts are remembered, but passwords are not stored.

**Sharing a folder.** In the **Propriedades** of a folder, the **Compartilhar** (Share) tab publishes the folder on the local network through Samba: share name, guest access and per-user permission. **Mostrar o status do Samba** (Show Samba status) checks whether the service is installed and running, and **Ver endereços** (See addresses) shows the addresses by which other computers reach the folder.

## 11. Compress and extract (7-Zip)

In the context menu of an archive: **Extrair aqui** (Extract here) and **Extrair para pasta com o nome do arquivo** (Extract to a folder named after the archive).

**Compactar…** (Compress…) opens a dialog with the archive name, the format (7z, zip, tar, gz or xz), the level (from Store to Ultra), an optional password and the option to also encrypt the file names. 7-Zip uses all cores.

## 12. Properties

`Alt+Enter` or **Propriedades** in the context menu.

- **File or folder**: location, size, space taken on disk, created, modified and accessed dates, permissions and owner. For folders, the size and the count of files and folders are computed in parallel, and the computation can be stopped. Symbolic links are not followed and are counted separately.
- **Several items**: the totals of the selection.
- **Drive**: capacity, used and free space, file system, device and encryption.

## 13. Terminal and cargo commands

`Shift+F4` opens the terminal in the current folder. The context menu of a folder has **Abrir no terminal** (Open in terminal) and, in folders with a `Cargo.toml`, the commands `cargo build`, `cargo build --release`, `cargo clean`, `cargo clean` followed by `build --release`, `cargo run`, `cargo run --release`, `cargo check`, `cargo test`, `cargo clippy` and `cargo update`, which run in the terminal with live output. In **Configurações → Menu das pastas: terminal** (Settings → Folder menu: terminal) you choose which items appear.

## 14. Settings

Every option takes effect immediately, with no Save button.

| Group | Options |
|---|---|
| Aparência (Appearance) | light, dark or system theme; language (Portuguese, English or the system's); row height of the list |
| Painel de detalhes (Details pane) | show or hide the pane on the right |
| Colunas da lista de arquivos (File list columns) | show or hide Modificado em, Tipo and Tamanho |
| Janela (Window) | remember position and size; open through X11/XWayland |
| Desempenho (threads de E/S) (Performance) | copy and delete scanners and workers; ready-made profiles; progress update interval |
| Pesquisa (Search) | also search in subfolders |
| Painel esquerdo ao abrir o app (Left pane at startup) | which groups start open |
| Menu das pastas: terminal (Folder menu: terminal) | which commands appear in the context menu |
| Arquivo de configuração (Configuration file) | where the preferences are stored |

About the window position: on Wayland, applications cannot choose their own position. The size is stored by the program. For the position, on KDE Plasma the **Criar regra** (Create rule) button creates a KWin window rule. The alternative is **Abrir via X11/XWayland** (Open through X11/XWayland), which remembers the position but makes the text less sharp at fractional scaling.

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

- **Preferences**: `GTFiles.conf`, in the same folder as the executable. In **Configurações → Arquivo de configuração** you can choose the current folder or a folder you enter. If the executable's folder is not writable, `~/.config/gt-files/settings.json` is used. The `GT_CONFIG` environment variable points to another file.
- **Log of unexpected errors**: `~/.local/state/gt-files/last-error.log`.
- **Menu shortcut**: `~/.local/share/applications/br.gt.Files.desktop`.

Warning: `cargo clean` deletes the `target/` folder and, with it, any `GTFiles.conf` that sits next to the executable.

## 17. Known limits

- Deletion is always permanent. There is no trash.
- The interface is available in Portuguese and English only. Dates are always shown as day/month/year.
- Files dragged from another program always land in the current folder, even when dropped on a subfolder.
- The **Subpastas** option of the advanced search and the **Pesquisar também nas subpastas** button of the quick search are the same preference.
- On Wayland, remembering the window position depends on a KDE rule or on opening through X11.
- The program is developed and tested on Linux. The code has a layer for Windows, which is not part of this version.
