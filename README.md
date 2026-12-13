<p align="center"><img src="assets/icons/br.gt.Files-128.png" width="88" alt="GT Files"></p>

<h1 align="center">GT Files</h1>

<p align="center"><strong>A Rust file manager for Windows and Linux</strong></p>

**English** · [Português](README.pt-BR.md) · [v0.0.13](https://github.com/germanohs/gtfiles/releases/tag/v0.0.13) · [Manual](docs/MANUAL.md) · [Benchmarks](docs/benchmark/README.md) · [MIT](LICENSE)

Browse folders in tabs, copy files in parallel and search inside a source tree. Read highlighted matches in place, then drag a file straight from the results into your editor.

## Download 0.0.13

| Platform | Download | After extraction |
|---|---|---|
| Windows x64 | [GTFiles.exe · ZIP](https://github.com/germanohs/gtfiles/releases/download/v0.0.13/GTFiles-0.0.13-windows-x86_64.zip) | Run `GTFiles.exe` |
| Linux x64 | [GTFiles · tar.gz](https://github.com/germanohs/gtfiles/releases/download/v0.0.13/GTFiles-0.0.13-linux-x86_64.tar.gz) | Run `./GTFiles` |

[Source code · ZIP](https://github.com/germanohs/gtfiles/releases/download/v0.0.13/GTFiles-0.0.13-source.zip) · [SHA-256](https://github.com/germanohs/gtfiles/releases/download/v0.0.13/SHA256SUMS) · [Release notes](https://github.com/germanohs/gtfiles/releases/tag/v0.0.13)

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
git clone --branch v0.0.13 https://github.com/germanohs/gtfiles.git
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
