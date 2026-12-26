# GT Files · Benchmarks

**English** · [Português](README.pt-BR.md) · [GT Files](../../README.md) · [0.0.13 technical report in Portuguese](../releases/v0.0.13.md)

## Startup on Wayland

On 26 December 2026, we launched each Linux x64 release five times in a virtual KWin session. Both opened the same folder of 100,000 empty text files on tmpfs with a 1200 × 800 window and update checks disabled. We reversed the order of the two versions each round.

| Median per process | 0.0.20 | 2.0.0 |
|---|---:|---:|
| CPU time in the first three seconds | 350 ms | 600 ms |
| Resident memory after three seconds | 185.1 MiB | 253.4 MiB |

CPU time combines user and kernel time from `/proc/PID/stat`. Memory is `VmRSS` from `/proc/PID/status`. These measurements describe resource use on one machine. They do not measure the delay until the window responds. [Measurements for each run](estudos/interface-wayland-2026-12-26.csv)

## Linux studies

- [Lowering the Btrfs writeback threshold from 64 to 32 MiB (Portuguese)](estudos/limite-32-mib-btrfs-2026-12-20.md) · [Raw measurements](estudos/limite-32-mib-btrfs-2026-12-20.csv)
- [Lowering the Btrfs writeback threshold from 96 to 64 MiB (Portuguese)](estudos/limite-64-mib-btrfs-2026-12-20.md) · [Raw measurements](estudos/limite-64-mib-btrfs-2026-12-20.csv)
- [Retesting the 44.8% time reduction on Samsung with Btrfs (Portuguese)](estudos/reteste-gravacao-btrfs-2026-12-20.md) · [Raw measurements](estudos/reteste-gravacao-btrfs-2026-12-20.csv)
- [Copying several large files to Samsung with Btrfs (Portuguese)](estudos/lotes-grandes-btrfs-2026-12-20.md) · [Raw measurements](estudos/lotes-grandes-btrfs-2026-12-20.csv)
- [Large files from Kingston to Samsung with Btrfs (Portuguese)](estudos/arquivos-grandes-btrfs-2026-12-20.md) · [Raw measurements](estudos/arquivos-grandes-btrfs-2026-12-20.csv)
- [Copying from Kingston to Samsung with Btrfs (Portuguese)](estudos/copia-btrfs-2026-12-20.md) · [Raw measurements](estudos/copia-btrfs-2026-12-20.csv)
- [Copying thousands of small files between SSDs (Portuguese)](estudos/arquivos-pequenos-ssd-2026-12-20.md) · [Raw measurements](estudos/arquivos-pequenos-ssd-2026-12-20.csv)
- [Copying between two NVMe SSDs in both directions (Portuguese)](estudos/copia-ssd-2026-12-20.md) · [Raw measurements](estudos/copia-ssd-2026-12-20.csv)
- [Copy performance, Properties and Undo on Linux (Portuguese)](estudos/copia-desfazer-2026-12-20.md) · [UI timings](estudos/copia-interface-2026-12-20.csv) · [Engine timings](estudos/copia-motor-2026-12-20.csv)
- [Refactoring, search and in-memory copies on Linux (Portuguese)](estudos/refatoracao-2026-12-20.md) · [Raw measurements](estudos/refatoracao-2026-12-20.csv)
- [Continuous writing across two Linux SSDs (Portuguese)](estudos/io-2026-12-19.md) · [Raw measurements](estudos/io-2026-12-19.csv)
- [Scheduling copies by file count and size (Portuguese)](estudos/fila-copia-2026-12-19.md) · [Raw measurements](estudos/fila-copia-2026-12-19.csv)
- [Linux changes included in 0.0.15](../../README.md#performance) · [Raw data](estudos/revisao-2026-12-18.csv) · [Method in Portuguese](estudos/revisao-2026-12-18.md)

## macOS · 0.0.14

[Reproduce these tests](../macOS.md#reproduce-the-benchmarks) · [48 copy measurements](v0.0.14/macos.csv) · [12 search measurements](v0.0.14/macos-search.csv) · [Chart generator](../../scripts/macos/plot-macos.py)

### Small files

GT Files took **75.8% less time** than Finder to copy **10,000 files of 4 KiB each** within one APFS volume. Across volumes, the medians were **2,415 ms** for GT Files and **3,023 ms** for Finder.

![Small-file copies in GT Files and Finder](v0.0.14/macos-small-en.svg)

We used the 0.0.14 universal app, revision macos.2. Each sample contained 100 folders of 100 files of 4 KiB each. We discarded one warm-up per app and verified all copies with SHA-256 outside the timer. Block cloning can speed up same-volume copies. [CSV](v0.0.14/macos-small.csv)

### Universal · 1 GiB

![Copying 1 GiB between APFS volumes with GT Files and Finder](v0.0.14/macos-large-en.svg)

In a macOS Sonoma 14.8.9 VM, GT Files recorded a median of **824.5 ms** and Finder **818.5 ms**. GT Files finished first in 2 of 6 rounds. [Raw timings](v0.0.14/macos-large.csv)

GT Files uses 8 MiB blocks and requests uncached destination writes for files of at least 1 GiB across volumes. We tested the universal ZIP on x86_64 Sonoma. The second volume was an image on the same virtual disk. We discarded one warm-up per app, alternated the order and verified every copy with SHA-256 outside the timer.

| Round | GT Files | Finder |
|---:|---:|---:|
| 1 | 763 ms | 854 ms |
| 2 | 835 ms | 783 ms |
| 3 | 814 ms | 859 ms |
| 4 | 1133 ms | 935 ms |
| 5 | 876 ms | 683 ms |
| 6 | 704 ms | 702 ms |

### Historical results (macos.1) · Copying with Finder

![GT Files and Finder copy times on the same APFS volume and across volumes](v0.0.14/macos-en.svg)

Medians in milliseconds, with the minimum and maximum time in parentheses.

| APFS destination | Sample | GT Files | Finder |
|---|---|---:|---:|
| Same volume | 10,000 × 4 KiB | **675.5 ms** (618–1,050) | 3,546.5 ms (3,056–3,966) |
| Same volume | 1 × 1 GiB | **37 ms** (33–40) | 79 ms (51–738) |
| Other volume | 10,000 × 4 KiB | **2,574 ms** (2,041–3,434) | 3,180 ms (3,066–4,275) |
| Other volume | 1 × 1 GiB | 3,448.5 ms (823–7,291) | **1,179 ms** (907–1,389) |

- **Environment.** macOS Sonoma 14.8.9 on an x86_64 QEMU/KVM VM with 8 vCPUs, 8 GiB of RAM and a 128 GiB virtual SATA disk. The second volume was a 4 GiB APFS sparse image on the same virtual disk. These times describe this VM. Cloning within a volume can avoid writing all the bytes.
- **Samples.** A folder containing 100 subfolders of 100 files of 4 KiB each, or a folder with one 1 GiB file of random bytes. Every copy used a fresh destination. Checks of file names, sizes and SHA-256 digests ran outside the timer and ignored `.DS_Store`. Every copy passed.
- **Timing.** AppleScript timed a synchronous Finder `duplicate` command. The [universal app](https://github.com/germanohs/gtfiles/tree/v0.0.14-macos.1) reported `wall_ms` from starting the operation until the GUI observed completion, with 32 directory scanners and 8 copy workers. Timing excluded application startup and preparation. There was no cache clearing or forced disk flush.
- **Variability.** Each test excluded one warm-up per program and alternated the order in the next six rounds. GT Files had the lower median in three scenarios. Finder won four of the six 1 GiB copies across volumes, where GT Files times ranged from 823 to 7,291 ms.

### Searching file contents

![GT Files and Spotlight content search times](v0.0.14/macos-search-en.svg)

Both commands returned the same 100 paths from 10,000 text files. GT Files scanned the contents in **33.92 ms** and Spotlight queried its existing index in **120.34 ms**.

The [search test](../../scripts/macos/benchmark-spotlight.command) used 100 folders with 100 plain text files of 4 KiB each. It verified all 10,000 indexed paths using a control word before querying `cobaltharvest`. Each query had to return the exact set of 100 matching paths. The [helper](../../examples/bench_macos_search.rs) calls the unindexed GT Files literal search engine. The `mdfind` command queries Spotlight. Timings include process startup and collecting the paths. Index construction and the Finder interface are excluded. The figures are medians of six alternating rounds after warm-up.

## Linux · 0.0.13

Linux on an Intel Core i9-14900HX with a Samsung 9100 PRO. Eight runs per version after warm-up, with alternating order. Copying within Btrfs can use reflinks. Search used 32 readers without an index. The small search differences varied across runs.

![Copy and search times on Linux](v0.0.13/times.png)

| Operation | 0.0.12 | 0.0.13 | Time change | Faster runs in 0.0.13 |
|---|---:|---:|---:|---:|
| Copy 123,966 files | 1,401.61 ms | 1,185.77 ms | -15.4% | 7/8 |
| Search for “no-undo” | 267.62 ms | 260.67 ms | -2.6% | 4/8 |
| “cod-estabel” · UTF-8 or Latin-1 | 222.80 ms | 203.06 ms | -8.9% | 5/8 |
| “cod-estabel” · strict auto detection | 73.93 ms | 72.89 ms | -1.4% | 5/8 |

For mixed encodings, use **Auto (UTF-8 → ISO-8859-1)**. It found 176,824 lines for `cod-estabel` versus 9,902 in strict mode. Compare times within the same mode.

[CSV](v0.0.13/medicoes.csv) · [Latin-1](v0.0.13/flex.csv)

## Windows · 0.0.14

![Copy and delete times on Windows](v0.0.14/windows.svg)

| Windows, same virtual disk | GT Files 0.0.14 | GT Files 0.0.13 | RustyFiles | File Explorer | `robocopy` / `rd` |
|---|---:|---:|---:|---:|---:|
| Copy: 10,000 small files (40 MB) | 1.16 s | 1.22 s | 1.72 s | 9.15 s | 1.55 s |
| Copy: 150 media files (3.3 GB) | 0.32 s | 0.33 s | 0.46 s | 0.83 s | 0.31 s |
| Copy: One 1.5 GB file | 0.33 s | 0.47 s | 0.33 s | 0.35 s | 0.33 s |
| Copy: One 4.3 GB file | 0.93 s | 1.77 s | 1.35 s | 1.38 s | 1.39 s |
| Delete: 10,000 small files (40 MB) | 0.26 s | 0.30 s | 0.30 s | 0.90 s | 0.41 s |
| Delete: 150 media files (3.3 GB) | 0.28 s | 0.28 s | 0.28 s | 0.28 s | 0.29 s |
| Delete: One 1.5 GB file | 0.001 s | 0.11 s | 0.11 s | 0.12 s | 0.11 s |
| Delete: One 4.3 GB file | 0.001 s | 0.27 s | 0.28 s | 0.30 s | 0.28 s |

Windows Server 2025 virtual machine (10 cores, 8 GB), copying within the virtual disk C: and then deleting the copy for good. No program had a window: GT Files through `tests/bench_engine.rs` with the app's default threads; RustyFiles through a small harness that calls its `fastcopy::transfer` and `fastdelete::delete_permanent` (source at commit c1114dd, built with the same `x86_64-pc-windows-gnu` target); File Explorer through `IFileOperation`, the engine that its Copy, Paste and Delete call, with no prompts (flags `0x0614`); `robocopy /MT:128` for the copy and `rd /s /q` for the delete. The five took turns in every run; median of 5 runs, 9 for the two large files. Files of 1 GiB or more skip the Windows cache in 0.0.14, which is also why their copy is deleted in about 1 ms. Real disks, hard drives and USB sticks were not tested. [CSV](v0.0.14/windows.csv)

## Linux · 0.0.14

![Copy and delete times for the Fontes folder on Linux](v0.0.14/linux.svg)

| Fontes folder, 123,966 files, 1,796 folders, 3.61 GB | Copy | Delete |
|---|---:|---:|
| **GT Files 0.0.14** | **1.20 s** (1.20 to 1.24) | **1.27 s** (1.17 to 1.34) |
| `cp -a --reflink=auto` / `rm -rf` | 1.54 s (1.51 to 2.04) | 1.37 s (0.90 to 1.38) |
| Nautilus | 3.53 s (3.51 to 3.82) | 6.22 s (6.16 to 6.39) |
| `rsync -a` | 8.77 s (7.90 to 8.94) | |
| Dolphin | 247.95 s (227.03 to 267.11) | 1.34 s (1.34 to 1.91) |

Same Samsung 9100 PRO with Btrfs, so every program except `rsync` cloned the blocks: about 165 MB of new space per copy, against 1.5 GB for `rsync`. Warm read cache, 3 runs with the order changing every run, in a private D-Bus session with a virtual KWin screen, so no window appeared on the desktop. Nautilus and Dolphin were driven over D-Bus, and their time ends when the copy is complete or the folder is gone. Every copy was checked, byte by byte in the first run and by count and size in the others, and the source stayed untouched. Script: [`scripts/linux/benchmark-outros.sh`](../../scripts/linux/benchmark-outros.sh). [Copy](v0.0.14/linux-copy.tsv) · [Delete](v0.0.14/linux-delete.tsv)

## Same-volume copy

![GT Files × GNU cp](v0.0.13/copy.png)

The 3.61 GB test includes 123,966 files. The warm-up copies were verified with SHA-256. File rates measure logical copies and exclude background disk flushes.

[GNU cp · ripgrep](v0.0.13/references.csv) · [CPU](v0.0.13/tune.csv) · [Threads](v0.0.13/sweep.csv)

## Content search

![Search scaling](v0.0.13/readers.png)

This separate test used strict mode for `cod-estabel` and flexible encoding for `no-undo`. The latter returned 1,997,187 matching lines in 94,766 files. Results include previews. The reader count can be changed under Dates and threads. [CSV](v0.0.13/readers.csv)

## SSD measurements

![Samsung 9100 PRO · fio](v0.0.13/iops-en.png)

These synthetic 4 KiB random reads measure the SSD separately from GT Files. At queue depth 16 per reader, moving from 16 to 32 readers increased IOPS by 1.2% and raised mean p99 latency from 650 to 5,833 microseconds. [CSV](v0.0.13/iops.csv)

## Historical tests

[0.0.12 · Linux](../releases/v0.0.12.md) · [0.0.11 · Linux](../releases/v0.0.11.md)

Reports in Portuguese: [0.0.10](../releases/v0.0.10.md) · [0.0.9](../releases/v0.0.9.md) · [0.0.8](../releases/v0.0.8.md) · [0.0.7](../releases/v0.0.7.md) · [0.0.7 × 0.0.6](v0.0.7/README.pt-BR.md)

<details>
<summary>Windows · GT Files 0.0.11 × RustyFiles</summary>

Windows Server 2025 VM, GT Files 0.0.11 and RustyFiles c1114dd. Each engine ran three times on the same virtual disk. The delete test permanently removed the test copy.

![Windows · GT Files 0.0.11 × RustyFiles](imagens/windows-vs-rustyfiles.svg)

[CSV](dados/windows-0.0.11-rustyfiles.csv) · [RustyFiles](https://github.com/gelenmedya/rustyfiles)

</details>

<details>
<summary>Earlier Linux and Windows charts, scripts and raw data</summary>

## Linux performance · 0.0.10 vs 0.0.11

Six runs per version after warm-up. Search time changed little. Median copy time and CPU time per frame increased. The ranges overlap for all three operations, so these measurements do not establish a consistent speedup.

![Linux performance · 0.0.10 vs 0.0.11](v0.0.11/times.png)

| Operation | 0.0.10 | 0.0.11 | Time change |
|---|---:|---:|---:|
| Literal search | 70.54 ms | 70.85 ms | +0.4% |
| Results panel · CPU/frame | 0.310 ms | 0.510 ms | +64.4% |
| Copy · 3.61 GB | 1494.6 ms | 1752.1 ms | +17.2% |

[CSV](v0.0.11/medicoes.csv)

On December 13, 2026 we alternated native builds on an Intel Core i9-14900HX with Btrfs. Round 0 warmed the cache and was excluded. Time change is the ratio of the medians minus one, expressed as a percentage.

- Literal search for `cod-estabel` without an index examined 123,966 files. Both versions returned the same fingerprint and 9,902 matching lines.
- The `no-undo` result set contained 94,766 files and 1,997,187 matching lines. Each run used the median of ten CPU timings for the 1500 × 480 egui panel across four scroll positions. This excludes GPU presentation and input latency.
- Copying 3,612,101,379 bytes on the same volume can benefit from Btrfs reflinks. SHA-256 checks covered all 123,966 files in both warm-up copies. The source file list, sizes, modes and modification times remained unchanged.

## Earlier benchmarks

> **About the name and the version.** The test was run on December 7, 2026 with version 4.0.42, when the program was still called GHS Explorer. GT Files 0.0.1 is the same code under the new name, and the test was not repeated after the rename. The screenshots of the Operations page are from the day of the test.

## GT Files 0.0.4 on Linux (December 9, 2026)

The Fontes folder (122,996 files, 1,742 folders, 3.6 GB) copied and then deleted with GT Files 0.0.4, the two KDE and GNOME file managers and the usual terminal commands. Same NVMe disk with Btrfs, block cloning on, warm read cache, 3 runs with the order of the programs rotating each run, in a private session with a virtual KWin screen. Raw data: [`dados/linux-0.0.4-copia.tsv`](dados/linux-0.0.4-copia.tsv) and [`dados/linux-0.0.4-exclusao.tsv`](dados/linux-0.0.4-exclusao.tsv).

### Copy

![Time to copy the Fontes folder with every program](imagens/other-tools-0.0.4.svg)

| Program | Run 1 | Run 2 | Run 3 | **Median** |
|---|---:|---:|---:|---:|
| **GT Files 0.0.4** | 1.588 | 2.093 | 2.201 | **2.093 s** |
| `cp -a --reflink=auto` | 3.025 | 1.608 | 2.963 | **2.963 s** |
| Nautilus 51.2 | 6.817 | 6.649 | 4.636 | **6.649 s** |
| `rsync -a` | 13.584 | 15.304 | 13.641 | **13.641 s** |
| Dolphin 26.08.3 | 360.326 | 326.723 | 250.815 | **326.723 s** |

### Delete

![Time to delete the Fontes folder with every program](imagens/delete-benchmark-0.0.4.svg)

| Program | Run 1 | Run 2 | Run 3 | **Median** |
|---|---:|---:|---:|---:|
| `rm -rf` | 1.071 | 1.409 | 1.042 | **1.071 s** |
| **GT Files 0.0.4** | 1.524 | 0.966 | 1.477 | **1.477 s** |
| Dolphin 26.08.3 | 1.706 | 1.536 | 1.181 | **1.536 s** |
| Nautilus 51.2 | 6.235 | 6.152 | 6.134 | **6.152 s** |

### What to make of it

- **The runs were noisy.** `cp` took from 1.6 to 3.0 s and Dolphin from 251 to 360 s. GT Files had the best median copy, but in its best run (1.59 s) `cp` took 1.61 s: the two cannot be told apart in this series. On delete `rm` was ahead in the median, and the range of GT Files (0.97 to 1.52 s) overlaps the one of Dolphin.
- **The first complete series was thrown away.** It ran with the Windows virtual machine open (8 GB of memory, with the PC swapping) and every program was about twice as slow, so it was redone with the machine closed. The series above is the second.
- **Check on the engine.** To see whether version 0.0.4 lost speed against 0.0.3, the engine test (`tests/bench_engine.rs`, the same engine without the window) was run 3 times next to `cp` and `rm`: GT Files copied in 2.38, 2.23 and 2.24 s (`cp`: 3.13, 3.11 and 3.10 s) and deleted in 1.74, 1.58 and 1.76 s (`rm`: 1.44, 1.77 and 1.57 s). So the engine is faster than `cp` and equal to `rm`. Version 0.0.3 was not measured again, so it is not known if 0.0.4 lost something on delete: the December 8 delete of 0.87 s was ahead of `rm`, and today it is not.
- **No Nautilus on the first try.** It was not installed that day and was installed for the second series.

The Operations page at the end of the last run of each (the program was in Portuguese; the clock is the engine's):

![GT Files 0.0.4, copy](imagens/gt-operacoes-copia-0.0.4.png)

![GT Files 0.0.4, delete](imagens/gt-operacoes-exclusao-0.0.4.png)

## GT Files 0.0.4 on Windows (December 9, 2026)

The first series on Windows, with the code of version 0.0.4. Two folders were copied and then deleted (permanent delete) with the GT Files engine, `robocopy` with several thread counts, `rd /s /q` and the engine of File Explorer. Times in seconds, median of 3 runs, with the order of the programs rotating each run. The source is always on the virtual disk (C:). The destination changes between two series: the virtual disk itself, and a folder of the PC shared with the virtual machine (Z:, a `virtiofs` share). Raw data: [`dados/windows-0.0.4.tsv`](dados/windows-0.0.4.tsv) (destination C:) and [`dados/windows-0.0.4-destino-z.tsv`](dados/windows-0.0.4-destino-z.tsv) (destination Z:).

### Destination on the virtual disk (C:): 40,000 small files (400 folders, 313 MiB)

![Time to copy on Windows, destination C:](imagens/windows-copy.svg)

![Time to delete on Windows, destination C:](imagens/windows-delete.svg)

| Program | Copy | Delete | GT Files is (copy / delete) |
|---|---:|---:|---:|
| **GT Files 0.0.4** | **4.92 s** | **2.33 s** | |
| `robocopy /MT:128` | 9.03 s | 4.79 s | 1.8x / 2.1x faster |
| `robocopy /MT:32` | 11.14 s | 5.06 s | 2.3x / 2.2x faster |
| `robocopy` (default, 1 thread) | 14.36 s | 4.14 s | 2.9x / 1.8x faster |
| `robocopy /MT:8` | 20.58 s | 4.18 s | 4.2x / 1.8x faster |
| File Explorer (`IFileOperation`) | 38.90 s | 6.60 s | 7.9x / 2.8x faster |

The delete column of the `robocopy` rows is `rd /s /q` on the copy that `robocopy` had just made. The `rd` bar of the chart is the median of its 12 runs, 4.28 s.

### Destination in the shared folder (Z:): 40,000 small files

![Time to copy on Windows, destination Z:](imagens/windows-z-copy.svg)

![Time to delete on Windows, destination Z:](imagens/windows-z-delete.svg)

| Program | Run 1 | Run 2 | Run 3 | **Median** (copy) | **Median** (delete) |
|---|---:|---:|---:|---:|---:|
| File Explorer | 86.36 | 87.37 | 92.74 | **87.37 s** | 516.38 s |
| **GT Files 0.0.4** | 99.36 | 90.76 | 93.43 | **93.43 s** | **38.03 s** |
| `robocopy` (default, 1 thread) | 97.83 | 113.56 | 95.36 | **97.83 s** | `rd`: 37.97 s |
| `robocopy /MT:8` | 105.28 | 122.18 | 117.22 | **117.22 s** | |
| `robocopy /MT:128` | 128.23 | 123.60 | 119.09 | **123.60 s** | |
| `robocopy /MT:32` | 129.45 | 125.83 | 119.79 | **125.83 s** | |

The delete column of the `robocopy` rows is `rd /s /q` on the copy `robocopy` had just made, median of its 12 runs.

Here the shared folder sets the pace, and the programs end up close: File Explorer copied 6% faster than GT Files, and GT Files and `rd` tied on delete (38.03 and 37.97 s). File Explorer took about 8.6 minutes to delete (499.5, 516.4 and 517.5 s), 13.6 times longer. More threads made `robocopy` slower, not faster, because they all wait on the same sharing layer.

### 4 large files (512 MiB each, 2 GiB)

| Program | Copy to C: | Copy to Z: |
|---|---:|---:|
| **GT Files 0.0.4** | **0.62 s** | 1.86 s |
| `robocopy /MT:8` | 0.57 s | 1.92 s |
| `robocopy /MT:128` | 0.63 s | 1.85 s |
| `robocopy /MT:32` | 0.80 s | 1.87 s |
| `robocopy` (default, 1 thread) | 0.93 s | 2.49 s |
| File Explorer (`IFileOperation`) | 0.94 s | 1.75 s |

With large files there is no clear winner on either disk: `robocopy /MT:8` was 8% faster than GT Files copying to C:, and File Explorer was the fastest to Z:. 2 GiB in 0.6 s is faster than the virtual disk writes, so these numbers measure mostly the system cache, for every program alike. Deleting four large files takes tens of milliseconds for everyone.

### How it was measured

- **Machine:** a virtual machine with Windows Server 2025 (QEMU/KVM, 16 virtual processors, 8 GB of memory, NTFS on a virtio disk with the host's write cache) on a Linux PC. The PC was running other programs during the test, which explains part of the variation between runs, mainly in `robocopy`. The Z: series ran with the PC low on memory (swapping), which probably made it slower than it would be on a quiet PC.
- **GT Files:** the copy and delete engine of the program, called directly by the test `tests/bench_engine.rs` (the default threads: 32 to scan and 8 to copy), timed from the request to the end of the operation. In an earlier measurement the same copy requested through the window took 4.5 to 4.7 s to C: and the delete 1.9 to 2.0 s; the Operations page of that run is below.
- **File Explorer:** the `IFileOperation` interface, the one File Explorer itself calls for Copy/Paste and Delete, with no window and no questions (the most favorable case for it). Called by [`scripts/windows/explorador.ps1`](../../scripts/windows/explorador.ps1).
- **`robocopy` and `rd`:** [`scripts/windows/mede.ps1`](../../scripts/windows/mede.ps1), which also runs the GT Files engine. The read cache was warmed before each series, so every program starts from the same state. The test folders are created by [`scripts/windows/gera-massa.ps1`](../../scripts/windows/gera-massa.ps1). The destination of the Z: series is `target/bench/win-dst` inside the project.
- Every copy was checked by number of files and bytes.

The Operations page at the end of a copy and of a delete through the window, to C: (the program was in Portuguese):

![GT Files 0.0.4 on Windows, copy: 40,000 files in 4.615 s](imagens/windows-operacoes-copia.png)

![GT Files 0.0.4 on Windows, delete: 40,000 files in 2.006 s](imagens/windows-operacoes-exclusao.png)

## GT Files 0.0.3 against other programs (December 8, 2026)

The Fontes folder (122,996 files, 1,742 folders, 3.6 GB) copied and then deleted with GT Files 0.0.3, the two KDE and GNOME file managers and the usual terminal commands. Same NVMe disk with Btrfs, block cloning on, warm read cache, median of 3 runs with the order of the programs rotating each run. Everything ran in a private session with a virtual KWin screen, so no window appeared on the desktop.

### Copy

![Time to copy the Fontes folder with every program](imagens/other-tools.svg)

| Program | Run 1 | Run 2 | Run 3 | **Median** | GT Files is |
|---|---:|---:|---:|---:|---:|
| **GT Files 0.0.3** | 1.134 | 1.134 | 1.184 | **1.134 s** | |
| `cp -a --reflink=auto` (GNU coreutils 9.12) | 1.415 | 1.363 | 1.496 | **1.415 s** | 1.2x faster |
| Nautilus 51.2 (GNOME Files) | 3.629 | 3.562 | 3.329 | **3.562 s** | 3.1x faster |
| `rsync -a` 3.5.2 | 10.485 | 11.376 | 11.623 | **11.376 s** | 10x faster |
| Dolphin 26.08.3 | 205.860 | 214.491 | 198.465 | **205.860 s** | 182x faster |

Every copy was verified: byte by byte in run 1 and by count of files, folders and bytes in the others. The source was only read and its fingerprint did not change. `rsync` does not clone blocks, so it wrote about 1.5 GB of data; the others took about 160 MB of new space.

### Delete

Each run deletes a fresh copy of the folder (permanent delete, not the trash).

![Time to delete the Fontes folder with every program](imagens/delete-benchmark.svg)

| Program | Run 1 | Run 2 | Run 3 | **Median** | GT Files is |
|---|---:|---:|---:|---:|---:|
| **GT Files 0.0.3** | 0.904 | 0.820 | 0.870 | **0.870 s** | |
| `rm -rf` (GNU coreutils 9.12) | 0.948 | 0.967 | 1.003 | **0.967 s** | 1.1x faster |
| Dolphin 26.08.3 | 1.343 | 1.092 | 1.147 | **1.147 s** | 1.3x faster |
| Nautilus 51.2 | 3.438 | 3.808 | 3.438 | **3.438 s** | 4.0x faster |

### How each one was timed

- **`cp`, `rsync`, `rm`:** from the start to the end of the command.
- **GT Files:** the program's own clock, from the request (the same path as Paste and as the confirmed Delete) to the end of the operation.
- **Nautilus:** the copy and the delete are requested through its D-Bus interface (`FileOperations2.CopyURIs` and `DeleteURIs`). Nautilus always asks before a permanent delete; the script presses Delete through accessibility, and the clock starts at that click.
- **Dolphin:** the "Copy to other view" and "Delete" actions, triggered over D-Bus in a Dolphin with a separate default profile, with the delete confirmation turned off.
- **End of Nautilus and Dolphin:** the script sees it from outside: the copy ends when the destination has all 122,996 files (checked every 0.25 s, so these times can be a few tenths of a second too long) and the delete ends when the folder is gone (checked every 0.05 s).

### What changed in 0.0.3

On December 8 GT Files 0.0.2 took 2.8 s for the same copy, against 1.6 s for `cp`. Version 0.0.3 writes each new file without a name and names it only when it is complete, opens each destination folder once per thread, does not re-check folders the scan already knows, and uses 4 copy threads on Btrfs, where more threads only compete for the same locks. Deleting now works folder by folder: each folder is opened once, without following links, and every file is checked (same inode, size and date as in the scan) and removed by name inside it, with 2 threads on Btrfs.

The Operations page at the end of a copy and of a delete (the program was in Portuguese; the clock is the engine's):

![GT Files 0.0.3, copy](imagens/gt-operacoes-copia-0.0.3.png)

![GT Files 0.0.3, delete](imagens/gt-operacoes-exclusao-0.0.3.png)

## The December 7 test with Dolphin (version 4.0.42)

![Time to copy the Fontes folder](imagens/copy-benchmark.svg)

### Result

**Fontes** folder (a real work folder; the name means "sources"): 122,996 files, 1,742 folders, 3,597,262,319 bytes (3.35 GiB), average size of 29 KB per file. Median of 3 runs of each program.

| Scenario | Dolphin 26.08.3 | GT Files | Difference |
|---|---:|---:|---:|
| With block cloning (the default on Btrfs) | 217.1 s | 2.5 s | 87.7x |
| The same, adding the `sync` after the copy | 217.2 s | 2.6 s | 83.5x |
| Without cloning: the 3.6 GB are really written | 216.3 s | 3.4 s | 64.1x |
| The same, adding the `sync` after the copy | 216.5 s | 3.6 s | 60.4x |

In files per second: GT Files copied about 49,700 files per second with cloning and 36,400 per second when writing the data (1.07 GB/s). Dolphin stayed at about 570 files per second in both scenarios.

A first series of the cloning scenario, run one hour earlier and without measuring the `sync`, gave 211.1 s for Dolphin and 2.4 s for GT Files (88.4x).

## Environment

| Item | Value |
|---|---|
| Processor | Intel Core i9-14900HX, 32 threads |
| Memory | 31 GiB |
| Disk | Samsung SSD 9100 PRO 1 TB (NVMe), source and destination on the same disk |
| File system | Btrfs (`noatime`, `compress=zstd:1`, `ssd`, `discard=async`) |
| System | CachyOS, kernel 7.3.8-1-cachyos, KDE Plasma 6.8.4 on Wayland |
| Dolphin | 26.08.3, with KIO 6.32.0 |
| GT Files | build 4.0.42 of December 7, 2026 (still under the name GHS Explorer), built in release mode with rustc 1.100.1 and `target-cpu=native` |
| GT Files threads | the program's default: 32 for scanning and 8 for copying |

## How it was measured

The test is the script [`scripts/linux/benchmark-copia.sh`](../../scripts/linux/benchmark-copia.sh). It guarantees the same conditions for both programs:

- **Same source and same destination disk.** The destination starts empty on every run.
- **Warm read cache for both.** Before starting, the script reads every file of the source once. The test does not measure cold reads from the disk.
- **Alternating order.** Run 1: Dolphin, then GT Files. Run 2: the other way around. Run 3: like the first.
- **Only the time of the operation.** The time each program takes to open its window is not counted.
- **Dolphin:** the copy is the "Copy to other view" action (the same engine as Paste, `KIO::copy`), triggered over D-Bus in a Dolphin opened with a separate default profile. The start is the call of the action and the end is the closing of the progress notification, both read from the D-Bus bus.
- **GT Files:** the copy follows the same path as Paste. The program itself reports the time between the copy request and the end of the operation.
- **`sync` measured separately.** Right after each copy the script runs `sync -f` on the destination and records how long it took. GT Files does not call `fsync` on its own.
- **Verification.** On every run the script counts the files, folders and bytes of the copy and compares them with the source. On run 1 of each program it also compares the contents, byte by byte (`diff -rq`). Every copy matched.
- **Source untouched.** The source is only read. The script computes a fingerprint of it (names, sizes and dates) before and after each series, and it did not change in any of them.

### The two scenarios

On Btrfs, when source and destination are on the same disk, both programs **clone the blocks** instead of rewriting the data. The 3.6 GB copy took only about 160 MB of new space on the disk, with Dolphin and with GT Files alike. In this scenario the disk hardly works and the test measures the cost each program has per file.

To also measure real writing, the second scenario creates the destination folder with `chattr +C` (no copy-on-write), which prevents cloning. There both programs wrote the data: each copy took about 3.95 GB of new space on the disk.

## Time of each run

Copy time and, in parentheses, the time of the `sync` that followed. In seconds.

**With block cloning**

| Run | Dolphin | GT Files |
|---|---:|---:|
| 1 | 217.104 (0.080) | 2.447 (0.154) |
| 2 | 217.367 (0.082) | 2.504 (0.136) |
| 3 | 215.402 (0.065) | 2.476 (0.118) |
| **Median** | **217.104** | **2.476** |

**Without cloning, writing the data**

| Run | Dolphin | GT Files |
|---|---:|---:|
| 1 | 216.321 (0.172) | 3.375 (0.210) |
| 2 | 219.168 (0.251) | 3.428 (0.338) |
| 3 | 212.677 (0.331) | 3.048 (0.084) |
| **Median** | **216.321** | **3.375** |

## First series with other programs (GT Files 0.0.2, December 8, 2026)

Before the 0.0.3 changes, the same Fontes folder, on the same disk and with block cloning, was also copied with GNOME's file manager and with the two usual terminal commands. GT Files is version 0.0.2. Median of 3 runs, with the order of the programs rotating each run; every copy was verified (byte by byte in run 1, by count and size in the others), and the source was left untouched.

| Program | Run 1 | Run 2 | Run 3 | **Median** | New space on disk |
|---|---:|---:|---:|---:|---:|
| `cp -a --reflink=auto` (GNU coreutils 9.12) | 1.665 | 1.610 | 1.586 | **1.610 s** | about 170 MB |
| GT Files 0.0.2 | 2.889 | 2.803 | 2.799 | **2.803 s** | about 170 MB |
| Nautilus 51.2 (GNOME Files) | 3.861 | 3.825 | 3.783 | **3.825 s** | about 175 MB |
| `rsync -a` 3.5.2 | 10.837 | 9.134 | 8.602 | **9.134 s** | about 1.5 GB |

What these numbers say:

- **`cp` was faster than GT Files**: 1.6 s against 2.8 s. `cp` is a terminal command, with no window, no inventory before starting and no progress report. GT Files first lists the whole tree and then copies in parallel, so it can show the percentage, the speed and the remaining time.
- **Among the file managers with a window, GT Files was the fastest measured**: 1.4 times faster than Nautilus (2.8 s against 3.8 s) and about 78 times faster than Dolphin (217.1 s in the December 7 series, not repeated on December 8).
- **`rsync` does not clone blocks**, so it wrote about 1.5 GB of data and is not directly comparable with the others.
- **GT Files took 2.8 s here and 2.5 s on December 7.** This series ran inside a virtual KWin session, so as not to show windows on the screen, which may cost a little. The other programs ran in the same session.
- **How each one was timed.** `cp` and `rsync`: from the start to the end of the command. Nautilus: the copy is requested through its D-Bus interface (`FileOperations2.CopyURIs`, the same engine as Paste), and the end is when the destination has all 122,996 files; the script checks this every 0.25 s and each check walks the tree, so Nautilus's time can be a few tenths of a second too long. GT Files: the program's own clock, as in the main test.

The Operations page of GT Files at the end of run 3 (the program was in Portuguese; 2.790 s on the engine's clock):

![GT Files, copy in the other-programs series](imagens/gt-operacoes-outros-programas.png)

## Small folder

To have a case anyone can repeat with the same files, the test was also run with the public source code of the `aws-lc-sys-0.47.0` crate: 2,091 files, 265 folders, 66.4 MB. Median of 3 runs.

| Scenario | Dolphin | GT Files | Difference |
|---|---:|---:|---:|
| With block cloning | 0.205 s | 0.076 s | 2.7x |
| Without cloning, writing the data | 0.212 s | 0.084 s | 2.5x |
| Without cloning, adding the `sync` | 0.392 s | 0.180 s | 2.2x |

## The effect of threads

The same copy of the Fontes folder (with cloning), GT Files only, changing the number of threads in **Configurações → Desempenho** (Settings → Performance). Median of 3 runs.

![GT Files time by number of threads](imagens/thread-scaling.svg)

| Scan threads / copy threads | Time | Gain over 1 thread |
|---|---:|---:|
| 1 / 1 | 5.632 s | |
| 2 / 2 | 3.861 s | 1.5x |
| 4 / 4 | 2.679 s | 2.1x |
| 8 / 8 | 2.489 s | 2.3x |
| 32 / 8 (default) | 2.387 s | 2.4x |
| 64 / 32 configured, 64 / 8 effective | 2.422 s | 2.3x |

On Btrfs the program caps copy threads at 8 on its own. That is why the last row does not improve.

## How to read these numbers

- **Most of the difference does not come from threads.** With a single thread GT Files took 5.6 s, against 211 to 217 s for Dolphin. Multithreading adds about 2.4x on top of that on this disk and this folder.
- **The difference grows with the size of the tree.** On the 2-thousand-file folder it is 2 to 3 times. On the 123-thousand-file folder it exceeds 60 times. Dolphin's cost per file was about 0.1 ms on the small folder and 1.8 ms on the large one. This is what was observed. The cause inside Dolphin and KIO was not investigated.
- **The result holds when the data is written.** Without cloning, with the 3.6 GB really written, GT Files took 3.4 s and Dolphin 216.3 s.
- **It is one machine, one disk and one file system.** Mechanical hard disks, USB sticks, ext4, XFS, network shares and cold-cache reads were not measured. On a slow disk, writing dominates the time and the difference tends to be smaller.
- **Dolphin was measured with a D-Bus monitor attached**, which is how the script sees the start and the end. The cost of that monitor was not measured separately.
- **Between the end of Dolphin's copy and its `sync` there is a gap of up to 0.5 s**, because the script checks for the end of the operation twice per second. This may make Dolphin's `sync` slightly shorter than it would be.
- **The names of the files in the Fontes folder are not published.** It is a real work folder. Only the count and the sizes appear here.

## Screenshots

The Operations page of GT Files at the end of the copy, with cloning (run 2, 2.494 s on the program's clock):

![GT Files, copy with cloning](imagens/gt-operacoes-clonagem.png)

Without cloning, writing the data (run 2, 3.421 s):

![GT Files, copy without cloning](imagens/gt-operacoes-gravacao.png)

With a single thread (5.626 s):

![GT Files, copy with 1 thread](imagens/gt-operacoes-1-thread.png)

The destination of the copy made by Dolphin, opened in a new Dolphin window after run 3:

![Dolphin, destination of the copy](imagens/dolphin-destino.png)

The clock shown on the Operations page is the copy engine's. The times in the tables are slightly longer (3 to 11 ms) because they count from the copy request.

## Raw data

The tables generated by the script are in [`dados/`](dados/), one line per copy. The column names are in Portuguese. Columns, in order: run (`rodada`), program (`ferramenta`: `dolphin` or `gt`, which is GT Files), copy time in milliseconds (`ms`), `sync` time in milliseconds (`sync_ms`), files (`arquivos`), folders (`pastas`) and bytes found in the copy, type of verification (`conferido`: `conteudo` when there was a byte-by-byte comparison, `contagem` when only the totals were compared) and new space taken on the disk, in bytes (`espaco_novo_bytes`).

| File | Test |
|---|---|
| [`fontes-clonagem.tsv`](dados/fontes-clonagem.tsv) | Fontes folder, with cloning |
| [`fontes-gravacao.tsv`](dados/fontes-gravacao.tsv) | Fontes folder, without cloning |
| [`fontes-clonagem-primeira-serie.tsv`](dados/fontes-clonagem-primeira-serie.tsv) | first series with cloning, without the `sync` column |
| [`pequena-clonagem.tsv`](dados/pequena-clonagem.tsv) and [`pequena-gravacao.tsv`](dados/pequena-gravacao.tsv) | small folder, in both scenarios |
| `threads-1x1.tsv` to `threads-64x32.tsv` | GT Files only, by number of threads, without the `sync` column |
| [`fontes-outros-programas.tsv`](dados/fontes-outros-programas.tsv) | other programs with GT Files 0.0.2 (`cp`, `rsync`, `nautilus`, `gt`), without the `sync` column |
| [`fontes-todos-copia.tsv`](dados/fontes-todos-copia.tsv) | GT Files 0.0.3 series, copy (`cp`, `rsync`, `nautilus`, `dolphin`, `gt`), without the `sync` column |
| [`fontes-todos-exclusao.tsv`](dados/fontes-todos-exclusao.tsv) | GT Files 0.0.3 series, delete (`rm`, `nautilus`, `dolphin`, `gt`); `conferido` is `apagado` when the folder was gone |

## How to reproduce

Requirements: KDE Plasma (with `dolphin`, `qdbus6`, `dbus-monitor` and `spectacle`), Python 3 and GT Files built. The screen must stay unlocked during the test. The script's messages are in Portuguese.

```bash
cargo build --release
```

Cloning scenario, 3 runs:

```bash
scripts/linux/benchmark-copia.sh /path/to/folder 3
```

Scenario without cloning (only makes a difference on Btrfs):

```bash
SEM_REFLINK=1 scripts/linux/benchmark-copia.sh /path/to/folder 3
```

GT Files only, with 1 scan thread and 1 copy thread:

```bash
SO_GT=1 GT_THREADS=1/1 scripts/linux/benchmark-copia.sh /path/to/folder 3
```

The script only reads the source folder. The copies go to `target/bench/copia/` and are deleted after being verified. The result is written to `target/bench/resultado.tsv` and the screenshots to `target/bench/shots/`. The Dolphin used in the test runs with a separate profile and does not touch your settings.

The other-programs series uses [`scripts/linux/benchmark-outros.sh`](../../scripts/linux/benchmark-outros.sh). It needs `kwin_wayland`, `nautilus`, `dolphin`, `qdbus6`, `rsync` and Python with AT-SPI (`at-spi2-core`), and runs everything in a private D-Bus session with a virtual KWin screen, so no window appears:

```bash
dbus-run-session -- scripts/linux/benchmark-outros.sh /path/to/folder . 3
```

Delete series (each run deletes a fresh copy made in `target/bench/copia/`):

```bash
MODO=exclusao dbus-run-session -- scripts/linux/benchmark-outros.sh /path/to/folder . 3
```

</details>
