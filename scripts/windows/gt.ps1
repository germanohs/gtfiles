# So o motor do GT Files, com varias quantidades de threads. Só escreve em Z:\Programacao\Rust\GTFiles\target\bench\win-dst.
param([string]$Set = 'pequenos', [int]$Rounds = 2, [string]$Threads = '32/8', [string]$Exe = 'C:\gt-build\bench.exe')
$env:GT_BENCH_SRC = "C:\gt-bench\src\$Set"; $env:GT_BENCH_DST = 'Z:\Programacao\Rust\GTFiles\target\bench\win-dst'; $env:GT_BENCH_ROUNDS = "$Rounds"
foreach ($t in $Threads.Split(',')) {
    $env:GT_BENCH_THREADS = $t
    & $Exe --ignored --nocapture 2>&1 | Select-String 'rodada|panicked|error' | % { $_.Line }
}
