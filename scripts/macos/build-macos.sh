#!/bin/bash
# Gera um único .app para Apple Silicon e Intel. Compatível com Bash 3.2 do macOS.
set -euo pipefail
cd "$(dirname "$0")/../.."

if [[ "$(uname -s)" != Darwin ]]; then
    echo "Este pacote requer macOS, Xcode Command Line Tools e Rust." >&2
    exit 1
fi
version=$(tr -d '\r\n' < VERSION)
if [[ ! "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
    echo "VERSION inválida." >&2
    exit 1
fi
export GT_NO_BUMP=1
export MACOSX_DEPLOYMENT_TARGET=12.0
export CARGO_TARGET_DIR="$PWD/target"
arm=aarch64-apple-darwin
intel=x86_64-apple-darwin

xcrun --sdk macosx --show-sdk-path >/dev/null
cargo build --locked --release --bin GTFiles --target "$arm" --target "$intel"

out="$CARGO_TARGET_DIR/macos"
mkdir -p "$out"
stage=$(mktemp -d "$out/build.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT
app="$stage/GT Files.app"
contents="$app/Contents"
binary="$contents/MacOS/GTFiles"
resources="$contents/Resources"
icons="$stage/GTFiles.iconset"
mkdir -p "$contents/MacOS" "$resources" "$icons"

xcrun lipo -create "$CARGO_TARGET_DIR/$arm/release/GTFiles" \
    "$CARGO_TARGET_DIR/$intel/release/GTFiles" -output "$binary"
xcrun lipo "$binary" -verify_arch arm64 x86_64
sed -e "s/@VERSION@/$version/g" -e "s/@MIN_OS@/$MACOSX_DEPLOYMENT_TARGET/g" \
    assets/macos/Info.plist > "$contents/Info.plist"
plutil -lint "$contents/Info.plist"

# O conjunto de ícones usa o mesmo desenho do executável e da barra de título.
for points in 16 32 128 256 512; do
    for scale in 1 2; do
        pixels=$((points * scale))
        suffix=""
        if [[ "$scale" == 2 ]]; then suffix="@2x"; fi
        png="$icons/icon_${points}x${points}${suffix}.png"
        source_icon="assets/icons/br.gt.Files-$pixels.png"
        if [[ -f "$source_icon" ]]; then
            cp "$source_icon" "$png"
        else
            sips -z "$pixels" "$pixels" assets/icons/br.gt.Files-512.png --out "$png" >/dev/null
        fi
    done
done
iconutil -c icns "$icons" -o "$resources/GTFiles.icns"
cp LICENSE assets/fonts/LICENSE-APACHE assets/fonts/LICENSE-MIT "$resources/"

# Assinatura ad hoc para testes locais. Não usa certificado de distribuição.
codesign --force --sign - --timestamp=none "$app"
codesign --verify --strict --all-architectures "$app"
zip="GTFiles-$version-macos-universal.zip"
ditto -c -k --keepParent "$app" "$stage/$zip"
mv -f "$stage/$zip" "$out/$zip"
printf 'Pacote para testes locais em %s\n' "$out/$zip"
