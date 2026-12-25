#!/bin/bash
# Compila os executáveis publicados, a partir do Linux: scripts/release/build.sh linux|windows
# Usa o número que está em VERSION, sem alterá-lo, e grava em target/package-<versão>/.
set -euo pipefail
cd "$(dirname "$0")/../.."

system="${1:-}"
export GT_NO_BUMP=1 CARGO_INCREMENTAL=0
export CARGO_TARGET_DIR="$PWD/target/package-$(tr -d '\r\n' < VERSION)/$system"
# O executável não leva os caminhos desta máquina nem instruções exclusivas deste processador.
export RUSTFLAGS="--remap-path-prefix=$PWD=/build/gtfiles --remap-path-prefix=$HOME=/build -C target-cpu=x86-64"

case "$system" in
linux)
    target=x86_64-unknown-linux-gnu
    sysroot="$PWD/target/debian12"
    [[ -d "$sysroot" ]] || python3 -I scripts/release/sysroot.py
    gcc="$sysroot/usr/lib/gcc/x86_64-linux-gnu/12"
    for arg in -fuse-ld=lld -Wl,--as-needed -Wl,--gc-sections -Wl,--icf=safe \
        "--sysroot=$sysroot" "--gcc-install-dir=$gcc" "--target=$target"; do
        RUSTFLAGS+=" -C link-arg=$arg"
    done
    export CC_x86_64_unknown_linux_gnu=clang
    export CFLAGS_x86_64_unknown_linux_gnu="-march=x86-64 -mtune=generic -ffile-prefix-map=$HOME=/build --sysroot=$sysroot --gcc-install-dir=$gcc --target=$target"
    ;;
windows)
    target=x86_64-pc-windows-gnu
    # O Rust do rustup traz a biblioteca padrão do Windows; o da distribuição, em geral, só a do Linux.
    PATH="$(dirname "$(rustup which cargo)"):$PATH"
    ;;
*)
    echo "Uso: $0 linux|windows" >&2
    exit 2
    ;;
esac

cargo build --locked --release --bin GTFiles --target "$target"
out="$CARGO_TARGET_DIR/$target/release"

if [[ "$system" == linux ]]; then
    # O README promete abrir com a glibc 2.35.
    glibc=$(readelf --version-info "$out/GTFiles" | grep -Eo 'GLIBC_[0-9.]+' | sort -Vu | tail -1)
    if [[ "$(printf '%s\n' "$glibc" GLIBC_2.35 | sort -V | tail -1)" != GLIBC_2.35 ]]; then
        echo "O executável exige $glibc, acima da 2.35." >&2
        exit 1
    fi
fi
echo "Pronto em $out"
