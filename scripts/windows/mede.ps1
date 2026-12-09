# Mede copia e exclusao: motor do GT Files x robocopy x rd. Só escreve em Z:\Programacao\Rust\GTFiles\target\bench\win-dst.
# A ordem dos programas gira a cada rodada, para nenhum ficar sempre atras do mesmo vizinho.
param([string]$Set = 'pequenos', [int]$Rounds = 3, [string]$Threads = '32/8', [string]$Exe = 'C:\gt-build\bench.exe')
$src = "C:\gt-bench\src\$Set"; $dst = 'Z:\Programacao\Rust\GTFiles\target\bench\win-dst'; $copy = "$dst\$Set"
if (-not $copy.StartsWith('Z:\Programacao\Rust\GTFiles\target\bench\win-dst\')) { throw 'destino fora de Z:\Programacao\Rust\GTFiles\target\bench\win-dst' }
function Ms([scriptblock]$b) { [int](Measure-Command $b).TotalMilliseconds }
function Count { (Get-ChildItem $copy -Recurse -File -Force | Measure-Object Length -Sum) | % { "$($_.Count)/$($_.Sum)" } }
# aquece o cache de leitura: todos partem do mesmo estado
Get-ChildItem $src -Recurse -File | % { $s = [IO.File]::OpenRead($_.FullName); $s.CopyTo([IO.Stream]::Null); $s.Dispose() }
$env:GT_BENCH_SRC = $src; $env:GT_BENCH_DST = $dst; $env:GT_BENCH_ROUNDS = '1'; $env:GT_BENCH_THREADS = $Threads
$tools = 'gtfiles', 0, 8, 32, 128
foreach ($r in 1..$Rounds) {
    foreach ($i in 0..($tools.Count - 1)) {
        $tool = $tools[($i + $r - 1) % $tools.Count]
        if ($tool -eq 'gtfiles') {
            $line = (& $Exe --ignored --nocapture 2>&1 | Select-String 'rodada') -replace 'rodada 1', "gtfiles`t$Set`t$r"
            Write-Output "$line`tposicao $($i + 1)"
            continue
        }
        $a = @($src, $copy, '/E', '/R:0', '/W:0', '/NFL', '/NDL', '/NJH', '/NJS', '/NP'); if ($tool) { $a += "/MT:$tool" }
        $c = Ms { robocopy @a | Out-Null }
        $n = Count
        $d = Ms { cmd /c rd /s /q $copy }
        Write-Output "robocopy-mt$tool`t$Set`t$r`tcopia_ms $c`texclusao_rd_ms $d`titens $n`tposicao $($i + 1)"
    }
}
