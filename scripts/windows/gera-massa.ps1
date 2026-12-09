# Massa de teste do GT Files dentro da maquina virtual. So cria coisas em C:\gt-bench.
$ErrorActionPreference = 'Stop'
$root = 'C:\gt-bench\src'
if (Test-Path $root) { Write-Output 'ja existe'; exit 0 }
$rnd = New-Object Random 2026
$buf = New-Object byte[] 16384
$rnd.NextBytes($buf)
$n = 0
foreach ($d in 0..399) {
    $dir = Join-Path $root ("pequenos\pasta-{0:d3}" -f $d)
    [IO.Directory]::CreateDirectory($dir) | Out-Null
    foreach ($f in 0..99) {
        $len = 200 + (($n * 7919) % 16000)
        $fs = [IO.File]::Create((Join-Path $dir ("arquivo-{0:d5}.dat" -f $n)))
        $fs.Write($buf, 0, $len); $fs.Dispose()
        $n++
    }
}
$big = New-Object byte[] 1048576
[IO.Directory]::CreateDirectory("$root\grandes") | Out-Null
foreach ($g in 0..3) {
    $fs = [IO.File]::Create("$root\grandes\grande-$g.bin")
    foreach ($i in 1..512) { $rnd.NextBytes($big); $fs.Write($big, 0, $big.Length) }
    $fs.Dispose()
}
[IO.Directory]::CreateDirectory('C:\gt-bench\dst') | Out-Null
Write-Output "pronto: $n arquivos pequenos e 4 grandes"
