#!/usr/bin/env python3
"""Baixa para target/debian12 as bibliotecas do Debian 12 com que build.sh liga o executável do Linux."""
import hashlib
import lzma
import os
import pathlib
import re
import shutil
import subprocess
from concurrent.futures import ThreadPoolExecutor

MIRROR = 'https://deb.debian.org/debian/'
ROOT = pathlib.Path(__file__).resolve().parents[2] / 'target' / 'debian12'
PACKAGES = 'libc6 libc6-dev linux-libc-dev libgcc-12-dev libgcc-s1 libstdc++6 zlib1g-dev zlib1g'.split()


def download(path):
    return subprocess.check_output(['curl', '-fsSL', '--retry', '2', MIRROR + path])


def fetch(name, index):
    entry = re.search(rf'^Package: {re.escape(name)}\n(?:.+\n)*', index, re.M)[0]
    field = dict(re.findall(r'^(Filename|SHA256): (.+)$', entry, re.M))
    deb = download(field['Filename'])
    if hashlib.sha256(deb).hexdigest() != field['SHA256']:
        raise SystemExit(f'{name}: o SHA-256 difere do índice do Debian')
    return subprocess.check_output(['bsdtar', '-xOf', '-', 'data.tar.*'], input=deb)


def main():
    # Só ganha o nome final quando está completa: build.sh usa a pasta sempre que ela existe.
    part = ROOT.with_name(ROOT.name + '.part')
    shutil.rmtree(part, ignore_errors=True)
    part.mkdir(parents=True)
    index = lzma.decompress(download('dists/bookworm/main/binary-amd64/Packages.xz')).decode()
    # Baixa todos ao mesmo tempo e extrai um por vez, sempre na mesma ordem.
    with ThreadPoolExecutor(len(PACKAGES)) as pool:
        for name, data in zip(PACKAGES, pool.map(lambda name: fetch(name, index), PACKAGES)):
            subprocess.run(['bsdtar', '-xf', '-', '-C', part], input=data, check=True)
            print(name, flush=True)

    # Links absolutos apontariam para as bibliotecas deste computador.
    for link in part.rglob('*'):
        if link.is_symlink() and link.readlink().is_absolute():
            real = part / link.readlink().relative_to('/')
            if real.exists():
                link.unlink()
                link.symlink_to(os.path.relpath(real, link.parent))
    loader = part / 'lib64' / 'ld-linux-x86-64.so.2'
    loader.parent.mkdir(exist_ok=True)
    if not loader.exists():
        loader.symlink_to('../lib/x86_64-linux-gnu/ld-linux-x86-64.so.2')
    part.rename(ROOT)


if __name__ == '__main__':
    main()
