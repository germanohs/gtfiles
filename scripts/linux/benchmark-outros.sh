#!/usr/bin/env bash
# Cópia e exclusão com outros programas, com a mesma origem e o mesmo disco (cache quente, destino
# vazio, ordem trocando a cada rodada). Roda numa sessão D-Bus privada com KWin virtual, então nada
# aparece na tela e as configurações do usuário não são lidas nem alteradas:
#   dbus-run-session -- scripts/linux/benchmark-outros.sh <origem> <raiz do projeto> [rodadas] ["cp rsync nautilus dolphin gt"]
#   MODO=exclusao dbus-run-session -- scripts/linux/benchmark-outros.sh <origem> <raiz> [rodadas] ["rm nautilus dolphin gt"]
# Na exclusão, cada rodada apaga uma cópia nova da origem (feita com `cp -a` antes de medir).
#
# Como cada programa é medido (do pedido até o fim, sem o tempo de abrir a janela):
#   cp, rsync, rm  o comando inteiro.
#   Nautilus       FileOperations2.CopyURIs / DeleteURIs por D-Bus; o fim é quando a contagem de
#                  arquivos no destino chega à da origem (cópia) ou a pasta some (exclusão). Na
#                  exclusão o relógio começa no clique em "Excluir" da pergunta que ele sempre faz.
#   Dolphin        ações "Copiar para outra exibição" e "Excluir" disparadas por D-Bus, num perfil à
#                  parte (sem a confirmação de exclusão); o fim é visto do mesmo jeito que no Nautilus.
#   GT Files       cenas GT_SCENE=copy / delete; o programa imprime o tempo entre o pedido e o fim.
#                  GT_THREADS=1/1 (inventário/trabalho) troca as threads; o padrão é 32/8.
set -euo pipefail
SRC=$(realpath "$1"); ROOT=$(realpath "$2"); RUNS=${3:-3}; MODO=${MODO:-copia}
if [ "$MODO" = exclusao ]; then TOOLS=${4:-"rm nautilus dolphin gt"}; else TOOLS=${4:-"cp rsync nautilus dolphin gt"}; fi
B=$ROOT/target/bench; OUT=$B/copia; TSV=$B/outros-$MODO.tsv; NAME=$(basename "$SRC"); GT=$ROOT/target/release/GTFiles
W=/dolphin/Dolphin_1
mkdir -p "$OUT" "$B/cfg" "$B/xdg" "$B/dolphin/config" "$B/dolphin/state" "$B/dolphin/data"
now() { date +%s%N; }
ms() { echo $(( ($(now) - $1) / 1000000 )); }
pause() { python3 -c "import time,sys; time.sleep(float(sys.argv[1]))" "$1"; }
url() { python3 -c "import sys,urllib.parse; print('file://'+urllib.parse.quote(sys.argv[1]))" "$1"; }
inventory() { find "$1" -printf '%y\t%s\n' | awk -F'\t' '$1=="f"{f++;b+=$2} $1=="d"{d++} END{printf "%d\t%d\t%d", f, d-1, b}'; }
fingerprint() { (cd "$1" && find . -printf '%P\t%y\t%s\t%T@\n' | LC_ALL=C sort | sha256sum | cut -d' ' -f1); }
used() { sync -f "$OUT"; df -B1 --output=used "$OUT" | tail -1 | tr -d ' '; }
remove_copy() { local d; d=$(realpath "$1"); case "$d" in "$OUT"/?*) rm -rf -- "$d" ;; *) echo "recusado: $d" >&2; exit 1 ;; esac; }
wait_files() { local i; for i in $(seq 1 14400); do [ "$(find "$1" -type f ! -name '*.part' 2>/dev/null | wc -l)" -ge "$SF" ] && return; pause 0.25; done; }
wait_gone() { local i; for i in $(seq 1 72000); do [ -e "$1" ] || return 0; pause 0.05; done; }

kwin_wayland --virtual --width 1600 --height 1000 --socket gt-bench --no-lockscreen --no-global-shortcuts --no-kactivities >/dev/null 2>&1 &
KWIN=$!
# Ao sair, fecha também o que o D-Bus abriu nesta sessão privada (portal, carteira...): só os
# processos que têm o endereço deste barramento, nunca os da sessão do usuário.
cleanup() {
    local p
    kill "$KWIN" 2>/dev/null || true
    for p in $(pgrep -u "$(id -u)"); do
        [ "$p" = $$ ] && continue
        tr '\0' '\n' 2>/dev/null <"/proc/$p/environ" |
            grep -qxF -e "DBUS_SESSION_BUS_ADDRESS=$DBUS_SESSION_BUS_ADDRESS" -e "DBUS_STARTER_ADDRESS=$DBUS_SESSION_BUS_ADDRESS" && kill "$p" 2>/dev/null
    done
    true
}
trap cleanup EXIT
sleep 3
export WAYLAND_DISPLAY=gt-bench QT_QPA_PLATFORM=wayland
# O que o D-Bus abrir nesta sessão (Nautilus, o indexador que ele chama...) usa preferências à parte,
# em arquivo: o indexador não varre a pasta pessoal no meio das medições.
mkdir -p "$B/gsettings/glib-2.0/settings"
printf '[org/freedesktop/tracker/miner/files]\nindex-recursive-directories=@as []\nindex-single-directories=@as []\nindex-removable-devices=false\nenable-monitors=false\n' \
    >"$B/gsettings/glib-2.0/settings/keyfile"
dbus-update-activation-environment GSETTINGS_BACKEND=keyfile XDG_CONFIG_HOME="$B/gsettings" GDK_BACKEND=wayland WAYLAND_DISPLAY=gt-bench
if [ "$MODO" = exclusao ] && [[ " $TOOLS " == *" nautilus "* ]]; then
    # Barramento de acessibilidade próprio (o padrão depende do systemd, que esta sessão não tem).
    AT_SPI_BUS_ADDRESS=$(dbus-daemon --config-file=/usr/share/defaults/at-spi2/accessibility.conf --print-address --fork)
    export AT_SPI_BUS_ADDRESS
    /usr/lib/at-spi2-registryd >/dev/null 2>&1 &
    sleep 1
    dbus-update-activation-environment AT_SPI_BUS_ADDRESS="$AT_SPI_BUS_ADDRESS"
fi
if [[ " $TOOLS " == *" nautilus "* ]]; then
    for _ in $(seq 1 40); do gdbus introspect --session --dest org.gnome.Nautilus --object-path /org/gnome/Nautilus/FileOperations2 >/dev/null 2>&1 && break; sleep 0.25; done
fi
# O Nautilus sempre pergunta antes de excluir de vez: o script aperta "Excluir" pela acessibilidade
# (AT-SPI) e o relógio começa nesse clique. Imprime a hora do clique em nanossegundos.
cat >"$B/confirmar.py" <<'PY'
import sys, time, gi
gi.require_version("Atspi", "2.0")
from gi.repository import Atspi
def find(node, depth=0):
    if node is None or depth > 40:
        return None
    try:
        name = (node.get_name() or "").lower()
        if node.get_role() == Atspi.Role.BUTTON and ("delet" in name or "exclu" in name):
            return node
        for i in range(node.get_child_count()):
            hit = find(node.get_child_at_index(i), depth + 1)
            if hit:
                return hit
    except Exception:
        pass
    return None
end = time.time() + 60
while time.time() < end:
    desk = Atspi.get_desktop(0)
    for i in range(desk.get_child_count()):
        app = desk.get_child_at_index(i)
        if app is not None and "nautilus" in (app.get_name() or "").lower():
            button = find(app)
            if button is not None:
                button.do_action(0)
                print(time.time_ns())
                sys.exit(0)
    time.sleep(0.05)
sys.exit(1)
PY
# Dolphin em perfil isolado, sem lembrar abas e sem confirmar a exclusão.
printf '[General]\nRememberOpenedTabs=false\nShowFullPath=false\n' >"$B/dolphin/config/dolphinrc"
printf '[Confirmations]\nConfirmDelete=false\n' >"$B/dolphin/config/kiorc"
S=
names() { qdbus6 | grep -o 'org.kde.dolphin-[0-9]*' | sort || true; }
dcall() { timeout 30 dbus-send --session --dest="$S" --type=method_call --print-reply "$W" "$@" >/dev/null || true; }
start_dolphin() {
    local before; before=$(names)
    XDG_CONFIG_HOME=$B/dolphin/config XDG_STATE_HOME=$B/dolphin/state XDG_DATA_HOME=$B/dolphin/data \
        setsid dolphin --new-window "$1" >/dev/null 2>&1 &
    S=
    for _ in $(seq 1 60); do S=$(comm -13 <(echo "$before") <(names) | head -1); [ -n "$S" ] && break; pause 0.25; done
    [ -n "$S" ] || { echo "o Dolphin não abriu" >&2; exit 1; }
    pause 2
}
stop_dolphin() { kill "${S##*-}" 2>/dev/null || true; pause 1; }

read -r SF SD SB <<<"$(inventory "$SRC")"
FP0=$(fingerprint "$SRC")
echo "origem: $SF arquivos, $SD pastas, $SB bytes; modo: $MODO"
find "$SRC" -type f -print0 | xargs -0 -P 16 -n 256 cat >/dev/null
TH=${GT_THREADS:-32/8}
printf '{"OperationProfileVersion":2,"CopyScanners":%s,"CopyWorkers":%s,"DeleteScanners":%s,"DeleteWorkers":%s}\n' \
    "${TH%/*}" "${TH#*/}" "${TH%/*}" "${TH#*/}" >"$B/cfg/gt-outros.conf"
gt() { # $1 = pasta aberta, demais = variáveis da cena
    env XDG_DATA_HOME="$B/xdg" GT_WAYLAND=1 GT_CONFIG="$B/cfg/gt-outros.conf" GT_SCREENSHOT="$B/gt-$MODO.png" "${@:2}" "$GT" "$1" 2>&1 |
        grep -a GT_BENCH | sed -n 's/.*wall_ms=\([0-9]*\).*/\1/p' | head -1
}

# Cópia: $1 = pasta de destino vazia.
copy_cp() { local t; t=$(now); cp -a --reflink=auto "$SRC" "$1/"; ms "$t"; }
copy_rsync() { local t; t=$(now); rsync -a "$SRC" "$1/"; ms "$t"; }
copy_nautilus() {
    local t; t=$(now)
    gdbus call --session --dest org.gnome.Nautilus --object-path /org/gnome/Nautilus/FileOperations2 \
        --method org.gnome.Nautilus.FileOperations2.CopyURIs "['$(url "$SRC")']" "$(url "$1")" "{}" >/dev/null
    wait_files "$1"; ms "$t"
}
copy_dolphin() {
    local t
    start_dolphin "$1"
    dcall org.kde.dolphin.MainWindow.openDirectories array:string:"$(url "$(dirname "$SRC")")","$(url "$1")" boolean:true
    pause 2
    dcall org.kde.dolphin.MainWindow.openFiles array:string:"$(url "$SRC")" boolean:false
    pause 2
    t=$(now); dcall org.kde.KMainWindow.activateAction string:copy_to_inactive_split_view
    wait_files "$1"; ms "$t"; stop_dolphin
}
copy_gt() { gt "$1" GT_SCENE=copy GT_COPY_SRC="$SRC" GT_COPY_DST="$1"; }

# Exclusão: $1 = pasta a apagar (uma cópia da origem).
delete_rm() { local t; t=$(now); rm -rf -- "$1"; ms "$t"; }
delete_nautilus() {
    local t
    gdbus call --session --dest org.gnome.Nautilus --object-path /org/gnome/Nautilus/FileOperations2 \
        --method org.gnome.Nautilus.FileOperations2.DeleteURIs "['$(url "$1")']" "{}" >/dev/null &
    t=$(python3 "$B/confirmar.py") || { echo "Nautilus: a pergunta de exclusão não apareceu" >&2; return 1; }
    wait_gone "$1"; ms "$t"
}
delete_dolphin() {
    local t
    start_dolphin "$(dirname "$1")"
    dcall org.kde.dolphin.MainWindow.openFiles array:string:"$(url "$1")" boolean:false
    pause 2
    t=$(now); dcall org.kde.KMainWindow.activateAction string:deletefile
    wait_gone "$1"; ms "$t"; stop_dolphin
}
delete_gt() { gt "$(dirname "$1")" GT_SCENE=delete GT_DELETE="$1"; }

printf 'rodada\tferramenta\tms\tarquivos\tpastas\tbytes\tconferido\tespaco_novo_bytes\n' >"$TSV"
read -ra T <<<"$TOOLS"
for r in $(seq 1 "$RUNS"); do
    k=$(( (r - 1) % ${#T[@]} ))
    for tool in "${T[@]:$k}" "${T[@]:0:$k}"; do
        dest=$OUT/$tool-$r; mkdir "$dest"
        if [ "$MODO" = exclusao ]; then
            cp -a --reflink=auto "$SRC" "$dest/"; sync -f "$OUT"; sleep 3
            t=$(delete_$tool "$dest/$NAME")
            ok=apagado; [ -e "$dest/$NAME" ] && ok=SOBROU
            printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\t\n' "$r" "$tool" "$t" "$SF" "$SD" "$SB" "$ok" | tee -a "$TSV"
        else
            sleep 3; u0=$(used)
            t=$(copy_$tool "$dest")
            if [ "$tool" = nautilus ] || [ "$tool" = dolphin ]; then sleep 2; fi
            u1=$(used)
            read -r f d b <<<"$(inventory "$dest/$NAME")"
            ok=contagem
            if [ "$f" != "$SF" ] || [ "$d" != "$SD" ] || [ "$b" != "$SB" ]; then ok=DIFERENTE
            elif [ "$r" -eq 1 ]; then if diff -rq "$SRC" "$dest/$NAME" >/dev/null; then ok=conteudo; else ok=DIFERENTE; fi; fi
            printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$r" "$tool" "$t" "$f" "$d" "$b" "$ok" "$((u1 - u0))" | tee -a "$TSV"
        fi
        remove_copy "$dest"
    done
done
echo "origem intacta: $([ "$FP0" = "$(fingerprint "$SRC")" ] && echo sim || echo NAO)"
