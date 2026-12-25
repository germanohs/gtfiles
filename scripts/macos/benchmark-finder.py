#!/usr/bin/env python3
"""Compara a cópia pela janela do GT Files e pelo Finder em uma sessão gráfica do macOS."""

import argparse
import csv
import hashlib
import os
from pathlib import Path
import re
import shutil
import stat
import statistics
import subprocess
import sys
import tempfile
import unicodedata


# Os caminhos chegam como argumentos. O relógio monotônico só inclui o evento
# síncrono de cópia, sem a inicialização do osascript ou a autorização do Finder.
FINDER = """
use framework "Foundation"
use scripting additions
on run argv
    set srcFolder to POSIX file (item 1 of argv) as alias
    set dstFolder to POSIX file (item 2 of argv) as alias
    set secondsLimit to (item 3 of argv) as integer
    set benchClock to current application's NSProcessInfo's processInfo()
    with timeout of secondsLimit seconds
        tell application "Finder" to get name of srcFolder
        tell application "Finder" to get name of dstFolder
        set t0 to (benchClock's systemUptime()) as real
        tell application "Finder" to duplicate srcFolder to dstFolder
        set t1 to (benchClock's systemUptime()) as real
    end timeout
    return round ((t1 - t0) * 1000)
end run
"""


def folder(path):
    path = path.expanduser()
    if path.is_symlink() or not path.is_dir():
        raise ValueError(f"Indique uma pasta existente, sem link simbólico em {path}")
    path = path.resolve(strict=True)
    if any(part.lower().endswith(".app") for part in path.parts):
        raise ValueError(f"Escolha uma pasta fora de pacotes .app ({path})")
    return path


def check_outside(src, directory):
    # samefile também reconhece grafias equivalentes em volumes APFS.
    if any(src.samefile(p) for p in (directory, *directory.parents)):
        raise ValueError(f"A pasta {directory} deve ficar fora da origem")


def manifest(root):
    """Inclui pastas vazias e valida os dados de cada arquivo fora do cronômetro."""
    root_info = root.lstat()
    if not stat.S_ISDIR(root_info.st_mode):
        raise ValueError(f"A pasta {root} foi substituída")
    dev = root_info.st_dev
    entries = {}
    pending = [root]
    while pending:
        directory = pending.pop()
        for path in directory.iterdir():
            info = path.lstat()
            if info.st_dev != dev or not (stat.S_ISDIR(info.st_mode) or stat.S_ISREG(info.st_mode)):
                raise ValueError(f"Link, montagem ou arquivo especial encontrado em {path}")
            key = unicodedata.normalize("NFC", str(path.relative_to(root)))
            if key in entries:
                raise ValueError(f"Nomes Unicode equivalentes em {path}")
            if stat.S_ISDIR(info.st_mode):
                if path.suffix.lower() == ".app":
                    raise ValueError(f"Pacote de aplicativo encontrado em {path}")
                entries[key] = None
                pending.append(path)
            elif path.name != ".DS_Store":
                digest = hashlib.sha256()
                with path.open("rb") as stream:
                    while block := stream.read(1024 * 1024):
                        digest.update(block)
                entries[key] = (info.st_size, digest.digest())
    return entries


def copy_finder(src, dst, timeout):
    proc = subprocess.run(
        ["/usr/bin/osascript", "-", str(src), str(dst), str(timeout)],
        input=FINDER, text=True, capture_output=True, timeout=timeout + 10,
    )
    if proc.returncode or not proc.stdout.strip().isdigit():
        raise RuntimeError(f"Falha no Finder. Verifique a permissão de Automação. {proc.stderr.strip()}")
    return int(proc.stdout)


def copy_gt(binary, src, dst, timeout):
    config = dst.parent / "GTFiles.conf"
    config.write_text('{"OperationProfileVersion":2,"CopyScanners":32,"CopyWorkers":8}', encoding="utf-8")
    env = {k: v for k, v in os.environ.items() if not k.startswith("GT_")}
    env.update(GT_CONFIG=str(config), GT_SCREENSHOT=str(dst.parent / "gt.png"),
               GT_SCENE="copy", GT_COPY_SRC=str(src), GT_COPY_DST=str(dst))
    proc = subprocess.run([str(binary), str(dst)], env=env, text=True, errors="replace",
                          capture_output=True, timeout=timeout + 10)
    result = re.search(r"GT_BENCH wall_ms=(\d+) [^\n]*erros=(\d+) threads=32/8\b", proc.stderr)
    if proc.returncode or not result or int(result[2]):
        raise RuntimeError(f"GT Files falhou ou não confirmou a medição. {proc.stderr[-800:]}")
    return int(result[1])


def measure(program, binary, src, work, expected, timeout):
    # Diretório novo por cópia. Em caso de falha, inclusive timeout de um evento
    # ainda em curso no Finder, deixamos o diretório intacto para inspeção.
    scratch = Path(tempfile.mkdtemp(prefix="gtfiles-bench-", dir=str(work)))
    identity = scratch.lstat()
    try:
        dst = scratch / "destino"
        dst.mkdir()
        destination = dst.lstat()
        if program == "Finder":
            elapsed = copy_finder(src, dst, timeout)
        else:
            elapsed = copy_gt(binary, src, dst, timeout)
        if not os.path.samestat(identity, scratch.lstat()) or not os.path.samestat(destination, dst.lstat()):
            raise RuntimeError("O diretório temporário mudou durante a cópia.")
        copy = dst / src.name
        if copy.is_symlink() or not copy.is_dir() or copy.is_mount():
            raise RuntimeError("Pasta de destino inválida ou ausente.")
        if manifest(copy) != expected:
            raise RuntimeError(f"{program} produziu uma árvore diferente em nomes, tamanhos ou SHA-256.")
        # Nunca remova uma árvore inesperada na raiz do ensaio, mesmo após
        # conferir a cópia. O Finder pode criar .DS_Store ao exibir uma pasta.
        for directory, child in [(scratch, dst), (dst, copy)]:
            for item in directory.iterdir():
                if item.name in {".DS_Store", "GTFiles.conf", "gt.png"} and stat.S_ISREG(item.lstat().st_mode):
                    if item.name == ".DS_Store" or (directory == scratch and program == "GT Files"):
                        continue
                if item.is_symlink() or not item.samefile(child):
                    raise RuntimeError(f"Item inesperado em {item}")
        if not os.path.samestat(identity, scratch.lstat()) or scratch.resolve() != scratch:
            raise RuntimeError("O diretório temporário mudou durante a verificação.")
        shutil.rmtree(scratch)
        return elapsed
    except BaseException:
        print(f"Confira a pasta temporária preservada em {scratch}", file=sys.stderr)
        raise


def benchmark(args):
    src, work = folder(args.origem), folder(args.trabalho)
    if src.is_mount() or src.parent == Path("/Volumes"):
        raise ValueError("Use uma subpasta de teste como origem, sem selecionar o volume inteiro.")
    check_outside(src, work)
    binary = args.gt.expanduser()
    if binary.suffix.lower() == ".app":
        binary = binary / "Contents/MacOS/GTFiles"
    if not binary.is_file() or not os.access(binary, os.X_OK):
        raise ValueError(f"Executável do GT Files ausente ou sem permissão em {binary}")
    binary = binary.resolve(strict=True)
    if args.csv:
        report = args.csv.expanduser()
        check_outside(src, report.parent.resolve(strict=True))
        if os.path.lexists(report):
            raise ValueError(f"Escolha um CSV novo. Já existe {report}")

    volume = "mesmo volume" if src.stat().st_dev == work.stat().st_dev else "volumes diferentes"
    print(f"Teste em {volume}. No mesmo volume APFS pode haver clonagem de blocos.")
    print("Tempo percebido até a conclusão, sem sincronização forçada com o disco.")
    print("Conferindo a origem por SHA-256. Arquivos .DS_Store ficam fora da conferência.")
    expected = manifest(src)
    files = sum(info is not None for info in expected.values())
    folders = len(expected) - files
    size = sum(info[0] for info in expected.values() if info is not None)
    if not files:
        raise ValueError("A origem precisa conter pelo menos um arquivo de teste.")
    print(f"{files} arquivos, {folders} subpastas e {size} bytes. GT Files com 32 scanners e 8 workers.")
    print("Deixe as pastas intactas. Autorize o acesso ao Finder se o macOS solicitar.")
    programs = ("GT Files", "Finder")
    rows = []
    for number in range(args.rodadas + 1):
        label = f"Rodada {number}" if number else "Aquecimento fora da mediana"
        for order, program in enumerate(programs if number % 2 else programs[::-1], 1):
            print(f"{label} · {program}", end=" … ", flush=True)
            ms = measure(program, binary, src, work, expected, args.timeout)
            print(f"{ms} ms · SHA-256 OK")
            if number:
                rows.append((number, order, program, ms, volume, files, folders, size))
    if manifest(src) != expected:
        raise RuntimeError("A origem mudou durante a medição. Resultados descartados.")
    for program in programs:
        median = statistics.median(row[3] for row in rows if row[2] == program)
        print(f"Mediana de {program} em {args.rodadas} rodadas = {median:g} ms")
    if args.csv:
        with report.open("x", encoding="utf-8", newline="") as stream:
            writer = csv.writer(stream)
            writer.writerow(("rodada", "ordem", "programa", "tempo_ms", "volume", "arquivos", "subpastas", "bytes"))
            writer.writerows(rows)
        print(f"Resultados em {report}")


def main():
    parser = argparse.ArgumentParser(description=__doc__, add_help=False)
    parser.add_argument("-h", "--help", action="help", help="mostra esta ajuda e sai")
    parser.add_argument("origem", type=Path, help="pasta de teste existente, sem links ou pacotes .app")
    parser.add_argument("trabalho", type=Path, help="pasta existente fora da origem, com espaço para uma cópia")
    parser.add_argument("--gt", type=Path, default=Path("/Applications/GT Files.app"),
                        help="pacote .app ou executável de release do GT Files")
    parser.add_argument("--rodadas", type=int, default=5, help="rodadas após o aquecimento (padrão 5)")
    parser.add_argument("--timeout", type=int, default=600, help="limite por cópia em segundos (padrão 600)")
    parser.add_argument("--csv", type=Path, help="CSV opcional, novo e fora da origem")
    args = parser.parse_args()
    if sys.platform != "darwin":
        parser.error("Execute no macOS com uma sessão gráfica aberta.")
    if args.rodadas < 1 or args.timeout < 1:
        parser.error("Rodadas e limite de tempo precisam ser positivos.")
    try:
        benchmark(args)
    except subprocess.TimeoutExpired:
        sys.exit("Tempo esgotado. Uma cópia do Finder ainda pode estar em andamento.")
    except (ValueError, OSError, RuntimeError) as error:
        sys.exit(f"Medição interrompida. {error}")


if __name__ == "__main__":
    main()
