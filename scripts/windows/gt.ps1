# So o motor do GT Files, com varias quantidades de threads. So escreve em C:\gt-bench\dst.
param([string]$Set = 'pequenos', [int]$Rounds = 2, [string]$Threads = '32/8', [string]$Exe = 'C:\gt-build\bench.exe')
$env:GT_BENCH_SRC = "C:\gt-bench\src\$Set"; $env:GT_BENCH_DST = 'C:\gt-bench\dst'; $env:GT_BENCH_ROUNDS = "$Rounds"
foreach ($t in $Threads.Split(',')) {
    $env:GT_BENCH_THREADS = $t
    & $Exe --ignored --nocapture 2>&1 | Select-String 'rodada|panicked|error' | % { $_.Line }
}
