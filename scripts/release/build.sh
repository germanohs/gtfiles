#!/bin/bash
# Compila o pacote de distribuição para Linux x86-64.
# Usa o número que está em VERSION, sem alterá-lo, e grava em target/package-<versão>/.
set -euo pipefail
cd "$(dirname "$0")/../.."

if (( $# > 1 )) || [[ "${1-linux}" != linux ]]; then
    echo "Uso: $0 [linux]" >&2
    exit 2
fi
export GT_NO_BUMP=1 CARGO_INCREMENTAL=0
export CARGO_TARGET_DIR="$PWD/target/package-$(tr -d '\r\n' < VERSION)/linux"
# O executável não leva os caminhos desta máquina nem instruções exclusivas deste processador.
export RUSTFLAGS="--remap-path-prefix=$PWD=/build/gtfiles --remap-path-prefix=$HOME=/build -C target-cpu=x86-64"

target=x86_64-unknown-linux-gnu
# O RUSTFLAGS do pacote substitui as opções locais, inclusive o linker.
export CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=clang
sysroot="$PWD/target/debian12"
[[ -d "$sysroot" ]] || python3 -I scripts/release/sysroot.py
gcc="$sysroot/usr/lib/gcc/x86_64-linux-gnu/12"
for arg in -fuse-ld=lld -Wl,--as-needed -Wl,--gc-sections -Wl,--icf=safe \
    "--sysroot=$sysroot" "--gcc-install-dir=$gcc" "--target=$target"; do
    RUSTFLAGS+=" -C link-arg=$arg"
done
export CC_x86_64_unknown_linux_gnu=clang
export CFLAGS_x86_64_unknown_linux_gnu="-march=x86-64 -mtune=generic -ffile-prefix-map=$HOME=/build --sysroot=$sysroot --gcc-install-dir=$gcc --target=$target"

cargo build --locked --release --bin GTFiles --target "$target"
out="$CARGO_TARGET_DIR/$target/release"

# O README promete abrir com a glibc 2.35.
glibc=$(readelf --version-info "$out/GTFiles" | grep -Eo 'GLIBC_[0-9.]+' | sort -Vu | tail -1)
if [[ "$(printf '%s\n' "$glibc" GLIBC_2.35 | sort -V | tail -1)" != GLIBC_2.35 ]]; then
    echo "O executável exige $glibc, acima da 2.35." >&2
    exit 1
fi
echo "Pronto em $out"
