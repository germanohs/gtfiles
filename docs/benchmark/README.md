# GT Files · Benchmarks

**English** · [Português](README.pt-BR.md) · [GT Files](../../README.md)

## Usability and performance on Linux

[Development build tests, December 26, 2026 (in Portuguese)](estudos/usabilidade-desempenho-2026-12-26.md) · Duplication, the Maquina DEV preset, navigation, search, file transfers and error recovery.

## Startup on Wayland

On 26 December 2026, we launched each Linux x64 release five times in a virtual KWin session. Both opened the same folder of 100,000 empty text files on tmpfs with a 1200 × 800 window and update checks disabled. We reversed the order of the two versions each round.

| Median per process | 0.0.20 | 2.0.0 |
|---|---:|---:|
| CPU time in the first three seconds | 350 ms | 600 ms |
| Resident memory after three seconds | 185.1 MiB | 253.4 MiB |

CPU time combines user and kernel time from `/proc/PID/stat`. Memory is `VmRSS` from `/proc/PID/status`. These measurements describe resource use on one machine. They do not measure the delay until the window responds. [Measurements for each run](estudos/interface-wayland-2026-12-26.csv)

[Benchmarks for previous versions](https://github.com/germanohs/gtfiles/blob/v2.0.1/docs/benchmark/README.md)
