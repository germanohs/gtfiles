#!/usr/bin/env bash
# Teste de cópia: Dolphin × GT Files, com a mesma pasta de origem, o mesmo disco de destino
# e as mesmas condições (cache de leitura quente, destino vazio, ordem alternada a cada rodada).
#
#   scripts/linux/benchmark-copia.sh <pasta de origem> [rodadas]
#   GT_THREADS=64/32 scripts/linux/benchmark-copia.sh <pasta de origem>   # inventário/cópia; padrão 32/8
#   SO_GT=1 ...                                                      # mede só o GT Files
#   SEM_REFLINK=1 ...                                                 # destino sem clonagem de blocos (btrfs)
#
# Em btrfs, XFS e bcachefs os dois programas clonam os blocos (reflink) quando origem e destino estão no
# mesmo disco: nenhum dado é regravado e o teste mede o custo por arquivo. Com SEM_REFLINK=1 a pasta de
# destino recebe `chattr +C` (sem cópia-na-escrita), o que impede a clonagem e obriga os dois a gravar os
# dados de verdade. Depois de cada cópia o teste mede também o `sync` (descarregar tudo no disco).
#
# A origem só é LIDA: o teste confere a "impressão digital" dela (nomes, tamanhos e datas) antes e
# depois. As cópias vão para target/bench/copia/ e cada uma é apagada depois de conferida.
# Requisitos: KDE Plasma (dolphin, qdbus6, dbus-monitor, spectacle) e `cargo build --release`.
#
# Como cada programa é medido (do início da operação até ela terminar, sem o tempo de abrir a janela):
#   Dolphin       ação "Copiar para outra exibição" (KIO::copy, o mesmo motor do Colar), disparada por
#                 D-Bus; início e fim lidos no barramento (chamada da ação → fim da notificação de progresso).
#   GT Files      cena `GT_SCENE=copy` (o mesmo caminho do Colar); o próprio programa imprime o tempo
#                 de parede entre pedir a cópia e a operação terminar.
set -euo pipefail

[ $# -ge 1 ] || { sed -n 2,9p "$0"; exit 2; }
SRC=$(realpath "$1")
RUNS=${2:-3}
THREADS=${GT_THREADS:-32/8}
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
B=$ROOT/target/bench
OUT=$B/copia
SHOTS=$B/shots
TSV=$B/resultado.tsv
GT=$ROOT/target/release/GTFiles
NAME=$(basename "$SRC")
W=/dolphin/Dolphin_1

[ -d "$SRC" ] || { echo "origem não é uma pasta: $SRC" >&2; exit 2; }
[ -x "$GT" ] || { echo "falta $GT (rode: cargo build --release)" >&2; exit 2; }
case "$SRC/" in "$ROOT"/*) echo "a origem não pode ficar dentro do projeto" >&2; exit 2 ;; esac
mkdir -p "$OUT" "$SHOTS" "$B/cfg" "$B/xdg" "$B/dolphin/config" "$B/dolphin/state" "$B/dolphin/data"

pause() { python3 -c "import time,sys; time.sleep(float(sys.argv[1]))" "$1"; }
url() { python3 -c "import sys,urllib.parse; print('file://'+urllib.parse.quote(sys.argv[1]))" "$1"; }
now() { date +%s%N; }
flush() { local t; t=$(now); sync -f "$OUT"; echo $((($(now) - t) / 1000000)); } # milissegundos do sync
used() { sync -f "$OUT"; df -B1 --output=used "$OUT" | tail -1 | tr -d ' '; }
inventory() { find "$1" -printf '%y\t%s\n' | awk -F'\t' '$1=="f"{f++;b+=$2} $1=="d"{d++} END{printf "%d\t%d\t%d", f, d-1, b}'; }
fingerprint() { (cd "$1" && find . -printf '%P\t%y\t%s\t%T@\n' | LC_ALL=C sort | sha256sum | cut -d' ' -f1); }
seen() { awk -v m="$1" '$8==m{f=1} END{exit !f}' "$2"; } # o log do monitor tem colunas separadas por TAB

# Apaga uma cópia de teste. Só aceita caminhos dentro de target/bench/copia/.
remove_copy() {
    local d
    d=$(realpath "$1")
    case "$d" in "$OUT"/?*) rm -rf -- "$d" ;; *) echo "recusado apagar fora de $OUT: $d" >&2; exit 1 ;; esac
}

echo "== Origem: $NAME"
read -r SRC_FILES SRC_DIRS SRC_BYTES <<<"$(inventory "$SRC")"
FP_BEFORE=$(fingerprint "$SRC")
echo "   $SRC_FILES arquivos, $SRC_DIRS pastas, $SRC_BYTES bytes"
echo "== Aquecendo o cache de leitura (as duas ferramentas partem do mesmo estado)"
find "$SRC" -type f -print0 | xargs -0 -P 16 -n 256 cat >/dev/null

# GT Files com preferências próprias do teste (não lê nem altera as do usuário).
printf '{"OperationProfileVersion":2,"CopyScanners":%s,"CopyWorkers":%s}\n' "${THREADS%/*}" "${THREADS#*/}" >"$B/cfg/gt.conf"
# Dolphin em perfil isolado (configuração padrão): não mexe na sessão nem nas abas do usuário.
[ -f "$HOME/.config/kdeglobals" ] && cp "$HOME/.config/kdeglobals" "$B/dolphin/config/" # só as cores do tema
printf '[General]\nRememberOpenedTabs=false\nShowFullPath=false\n' >"$B/dolphin/config/dolphinrc"
names() { qdbus6 | grep -o 'org.kde.dolphin-[0-9]*' | sort; }
S=
dcall() { dbus-send --session --dest="$S" --type=method_call --print-reply "$W" "$@" >/dev/null; }

start_dolphin() { # abre uma janela nova do Dolphin (processo próprio) em $1 e guarda o nome dela em S
    local before dir=${1:-$OUT}
    before=$(names)
    XDG_CONFIG_HOME=$B/dolphin/config XDG_STATE_HOME=$B/dolphin/state XDG_DATA_HOME=$B/dolphin/data \
        setsid dolphin --new-window "$dir" >/dev/null 2>&1 &
    S=
    for _ in $(seq 1 40); do
        S=$(comm -13 <(echo "$before") <(names) | head -1)
        [ -n "$S" ] && break
        pause 0.25
    done
    [ -n "$S" ] || { echo "o Dolphin não abriu" >&2; exit 1; }
    pause 2
}

# Captura o resultado numa janela nova do Dolphin, aberta só na pasta de destino (a janela usada na
# cópia mostra também a pasta de origem e as vizinhas dela).
shot_dolphin() { # $1 = pasta de destino, $2 = arquivo da captura
    local js=$B/ativar-dolphin.js id
    kill "${S##*-}" 2>/dev/null || true
    pause 1
    start_dolphin "$1"
    printf 'for (const w of workspace.windowList()) { if (w.pid === %s) { workspace.activeWindow = w; } }\n' "${S##*-}" >"$js"
    id=$(qdbus6 org.kde.KWin /Scripting org.kde.kwin.Scripting.loadScript "$js" gt-bench-ativar) || return 0
    qdbus6 org.kde.KWin "/Scripting/Script$id" org.kde.kwin.Script.run >/dev/null || true
    pause 1.5
    timeout 20 spectacle -b -a -n -o "$2" >/dev/null 2>&1 || true
    qdbus6 org.kde.KWin /Scripting org.kde.kwin.Scripting.unloadScript gt-bench-ativar >/dev/null || true
}

run_dolphin() { # $1 = pasta de destino (vazia), $2 = arquivo da captura (opcional); imprime "ms sync_ms"
    local dest=$1 log=$B/dbus-$(basename "$1").log mon mon2 t0 t1 i sync_ms
    start_dolphin
    dcall org.kde.dolphin.MainWindow.openDirectories array:string:"$(url "$(dirname "$SRC")")","$(url "$dest")" boolean:true
    pause 2
    dcall org.kde.dolphin.MainWindow.openFiles array:string:"$(url "$SRC")" boolean:false
    pause 2
    [ "$(qdbus6 "$S" "$W/actions/copy_to_inactive_split_view" org.qtproject.Qt.QAction.enabled)" = true ] ||
        { echo "Dolphin: a pasta de origem não ficou selecionada" >&2; return 1; }
    # Monitor 1: só os cabeçalhos das mensagens (carimbos de tempo), sem o conteúdo.
    dbus-monitor --session --profile >"$log" 2>/dev/null &
    mon=$!
    # Monitor 2: a marca "terminated" que o Dolphin manda à notificação de progresso quando o trabalho
    # inteiro termina (o resto do conteúdo, que cita nomes de arquivos, é descartado na hora).
    dbus-monitor --session "type='method_call',interface='org.kde.JobViewV3',member='update'" 2>/dev/null \
        > >(grep --line-buffered -E '^method call|"terminated"' >"$log.fim") &
    mon2=$!
    pause 0.7
    dcall org.kde.KMainWindow.activateAction string:copy_to_inactive_split_view
    for i in $(seq 1 7200); do
        # O fim do trabalho chega de um destes dois jeitos, conforme a duração da cópia.
        grep -q '"terminated"' "$log.fim" && break
        seen terminate "$log" && break
        # Cópia curta demais para ganhar notificação: vale o último aviso `FilesAdded` do KIO.
        [ "$i" -gt 10 ] && ! seen requestView "$log" && seen FilesAdded "$log" && break
        pause 0.5
    done
    sync_ms=$(flush)
    kill "$mon" "$mon2" 2>/dev/null || true
    t0=$(awk '$8=="activateAction"{print $2; exit}' "$log")
    t1=$(awk '/^method call/{split($3,a,"="); t=a[2]} /"terminated"/{print t; exit}' "$log.fim")
    [ -n "$t1" ] || t1=$(awk '$8=="terminate"{print $2; exit}' "$log")
    [ -n "$t1" ] || t1=$(awk '$8=="FilesAdded"{t=$2} END{print t}' "$log")
    [ -z "${2:-}" ] || shot_dolphin "$dest" "$2"
    kill "${S##*-}" 2>/dev/null || true # fecha a janela de teste do Dolphin
    python3 -c "import sys; print(round((float(sys.argv[2])-float(sys.argv[1]))*1000), sys.argv[3])" "$t0" "$t1" "$sync_ms"
}

run_gt() { # $1 = pasta de destino (vazia), $2 = arquivo da captura; imprime "ms sync_ms"
    local line
    # XDG_DATA_HOME à parte: o binário de release não regrava o atalho do menu do usuário.
    XDG_DATA_HOME=$B/xdg GT_CONFIG=$B/cfg/gt.conf GT_SCREENSHOT=$2 GT_SCENE=copy \
        GT_COPY_SRC=$SRC GT_COPY_DST=$1 "$GT" "$1" 2>&1 | grep -a --line-buffered GT_BENCH |
        while read -r line; do echo "$line sync_ms=$(flush)"; done | # sync assim que a cópia termina
        tee -a "$B/gt-bench.log" | sed -n 's/.*wall_ms=\([0-9]*\).*sync_ms=\([0-9]*\).*/\1 \2/p'
}

if [ -n "${SEM_REFLINK:-}" ]; then
    echo "== Cenário: destino sem clonagem (chattr +C), os dados são gravados de verdade"
else
    echo "== Cenário: destino comum (os programas clonam os blocos se o sistema de arquivos permitir)"
fi
printf 'rodada\tferramenta\tms\tsync_ms\tarquivos\tpastas\tbytes\tconferido\tespaco_novo_bytes\n' >"$TSV"
: >"$B/gt-bench.log"
for r in $(seq 1 "$RUNS"); do
    order="dolphin gt"
    [ $((r % 2)) -eq 0 ] && order="gt dolphin"
    [ -z "${SO_GT:-}" ] || order=gt
    for tool in $order; do
        dest=$OUT/$tool-$r
        mkdir "$dest"
        if [ -n "${SEM_REFLINK:-}" ]; then
            chattr +C "$dest"
            lsattr -d "$dest" | awk '{exit !($1 ~ /C/)}' || { echo "chattr +C não pegou em $dest" >&2; exit 1; }
        fi
        pause 3
        u0=$(used)
        shot=
        [ "$r" -eq "$RUNS" ] && shot=$SHOTS/dolphin-rodada-$r.png
        if [ "$tool" = dolphin ]; then res=$(run_dolphin "$dest" "$shot"); else res=$(run_gt "$dest" "$SHOTS/gt-${THREADS/\//x}-rodada-$r.png"); fi
        read -r ms sync_ms <<<"$res"
        u1=$(used)
        read -r f d b <<<"$(inventory "$dest/$NAME")"
        ok=contagem
        if [ "$f" != "$SRC_FILES" ] || [ "$d" != "$SRC_DIRS" ] || [ "$b" != "$SRC_BYTES" ]; then
            ok=DIFERENTE
        elif [ "$r" -eq 1 ]; then # na primeira rodada compara também o conteúdo, byte a byte
            if diff -rq "$SRC" "$dest/$NAME" >/dev/null; then ok=conteudo; else ok=DIFERENTE; fi
        fi
        printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$r" "$tool" "$ms" "$sync_ms" "$f" "$d" "$b" "$ok" "$((u1 - u0))" | tee -a "$TSV"
        remove_copy "$dest"
    done
done

FP_AFTER=$(fingerprint "$SRC")
echo "== Origem intacta: $([ "$FP_BEFORE" = "$FP_AFTER" ] && echo sim || echo NÃO) ($FP_AFTER)"
python3 - "$TSV" <<'EOF'
import csv, statistics, sys
rows = list(csv.DictReader(open(sys.argv[1]), delimiter="\t"))
med, tot = {}, {}
for t in ("dolphin", "gt"):
    mine = [r for r in rows if r["ferramenta"] == t]
    if mine:
        med[t] = statistics.median(int(r["ms"]) for r in mine)
        tot[t] = statistics.median(int(r["ms"]) + int(r["sync_ms"]) for r in mine)
        print(f"== {t}: mediana {med[t] / 1000:.3f} s (com o sync: {tot[t] / 1000:.3f} s)")
if len(med) == 2:
    print(f"== GT Files foi {med['dolphin'] / med['gt']:.1f}x mais rápido (mediana); com o sync, {tot['dolphin'] / tot['gt']:.1f}x")
EOF
