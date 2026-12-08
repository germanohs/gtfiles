#!/usr/bin/env bash
# Teste de cópia com outros programas: cp, rsync, Nautilus (pela interface D-Bus) e GT Files, com a
# mesma origem e o mesmo disco (cache quente, destino vazio, ordem trocando a cada rodada). Roda numa
# sessão D-Bus privada com KWin virtual, então nada aparece na tela:
#   dbus-run-session -- scripts/benchmark-outros.sh <origem> <raiz do projeto> [rodadas] ["cp rsync nautilus gt"]
set -euo pipefail
SRC=$(realpath "$1"); ROOT=$(realpath "$2"); RUNS=${3:-3}; TOOLS=${4:-"cp rsync nautilus gt"}
B=$ROOT/target/bench; OUT=$B/copia; TSV=$B/outros.tsv; NAME=$(basename "$SRC"); GT=$ROOT/target/release/GTFiles
mkdir -p "$OUT" "$B/cfg"
now() { date +%s%N; }
ms() { echo $(( ($(now) - $1) / 1000000 )); }
url() { python3 -c "import sys,urllib.parse; print('file://'+urllib.parse.quote(sys.argv[1]))" "$1"; }
inventory() { find "$1" -printf '%y\t%s\n' | awk -F'\t' '$1=="f"{f++;b+=$2} $1=="d"{d++} END{printf "%d\t%d\t%d", f, d-1, b}'; }
fingerprint() { (cd "$1" && find . -printf '%P\t%y\t%s\t%T@\n' | LC_ALL=C sort | sha256sum | cut -d' ' -f1); }
used() { sync -f "$OUT"; df -B1 --output=used "$OUT" | tail -1 | tr -d ' '; }
remove_copy() { local d; d=$(realpath "$1"); case "$d" in "$OUT"/?*) rm -rf -- "$d" ;; *) echo "recusado: $d" >&2; exit 1 ;; esac; }

kwin_wayland --virtual --width 1600 --height 1000 --socket gt-bench --no-lockscreen --no-global-shortcuts --no-kactivities >/dev/null 2>&1 &
KWIN=$!; trap 'kill $KWIN ${NAUT:-} 2>/dev/null || true' EXIT
sleep 3
export WAYLAND_DISPLAY=gt-bench
NAUT=
if [[ " $TOOLS " == *" nautilus "* ]]; then
    GDK_BACKEND=wayland nautilus --gapplication-service >/dev/null 2>&1 & NAUT=$!
    for _ in $(seq 1 40); do gdbus introspect --session --dest org.gnome.Nautilus --object-path /org/gnome/Nautilus/FileOperations2 >/dev/null 2>&1 && break; sleep 0.25; done
fi
read -r SF SD SB <<<"$(inventory "$SRC")"
FP0=$(fingerprint "$SRC")
echo "origem: $SF arquivos, $SD pastas, $SB bytes"
find "$SRC" -type f -print0 | xargs -0 -P 16 -n 256 cat >/dev/null
printf '{"OperationProfileVersion":2,"CopyScanners":32,"CopyWorkers":8}\n' >"$B/cfg/gt-outros.conf"

run_cp() { local t; t=$(now); cp -a --reflink=auto "$SRC" "$1/"; ms "$t"; }
run_rsync() { local t; t=$(now); rsync -a "$SRC" "$1/"; ms "$t"; }
run_nautilus() {
    local t n=0 i
    t=$(now)
    gdbus call --session --dest org.gnome.Nautilus --object-path /org/gnome/Nautilus/FileOperations2 \
        --method org.gnome.Nautilus.FileOperations2.CopyURIs "['$(url "$SRC")']" "$(url "$1")" "{}" >/dev/null
    for i in $(seq 1 14400); do
        n=$(find "$1" -type f 2>/dev/null | wc -l)
        [ "$n" -ge "$SF" ] && break
        sleep 0.25
    done
    ms "$t"
}
run_gt() {
    XDG_DATA_HOME=$B/xdg GT_WAYLAND=1 GT_CONFIG=$B/cfg/gt-outros.conf GT_SCREENSHOT=$B/gt-outros.png GT_SCENE=copy \
        GT_COPY_SRC=$SRC GT_COPY_DST=$1 "$GT" "$1" 2>&1 | grep -a GT_BENCH | sed -n 's/.*wall_ms=\([0-9]*\).*/\1/p' | head -1
}

printf 'rodada\tferramenta\tms\tarquivos\tpastas\tbytes\tconferido\tespaco_novo_bytes\n' >"$TSV"
read -ra T <<<"$TOOLS"
for r in $(seq 1 "$RUNS"); do
    k=$(( (r - 1) % ${#T[@]} ))
    for tool in "${T[@]:$k}" "${T[@]:0:$k}"; do
        dest=$OUT/$tool-$r; mkdir "$dest"; sleep 3
        u0=$(used)
        t=$(run_$tool "$dest")
        [ "$tool" = nautilus ] && sleep 2
        u1=$(used)
        read -r f d b <<<"$(inventory "$dest/$NAME")"
        ok=contagem
        if [ "$f" != "$SF" ] || [ "$d" != "$SD" ] || [ "$b" != "$SB" ]; then ok=DIFERENTE
        elif [ "$r" -eq 1 ]; then if diff -rq "$SRC" "$dest/$NAME" >/dev/null; then ok=conteudo; else ok=DIFERENTE; fi; fi
        printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$r" "$tool" "$t" "$f" "$d" "$b" "$ok" "$((u1 - u0))" | tee -a "$TSV"
        remove_copy "$dest"
    done
done
echo "origem intacta: $([ "$FP0" = "$(fingerprint "$SRC")" ] && echo sim || echo NAO)"
