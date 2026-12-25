#!/usr/bin/env python3
"""Gera os gráficos de cópia e pesquisa no macOS a partir dos CSVs conferidos."""

import csv
from pathlib import Path
from statistics import median
from xml.sax.saxutils import escape


DIRECTORY = Path(__file__).resolve().parents[2] / "docs/benchmark/v0.0.14"
SCENARIOS = ("small", "large", "cross-small", "cross-large")
PROGRAMS = ("GT Files", "Finder")
COLORS = ("#0078D4", "#52657b")


def read_medians(path, scenarios=SCENARIOS):
    """Exige seis pares completos por cenário, sem incluir o aquecimento."""
    runs = {}
    with path.open(encoding="utf-8-sig", newline="") as stream:
        for row in csv.DictReader(stream):
            key, app = row["scenario"], row["program"]
            n, order, ms = (int(row[f]) for f in ("round", "order", "time_ms"))
            sample = (10_000, 40_960_000) if key.endswith("small") else (1, 1 << 30)
            if (key not in scenarios or app not in PROGRAMS or not 1 <= n <= 6
                    or order not in (1, 2) or ms <= 0 or row["sha256"] != "OK"
                    or (int(row["files"]), int(row["bytes"])) != sample
                    or (key, n, app) in runs):
                raise ValueError(f"Medição inválida ou repetida em {path}: {row}")
            runs[key, n, app] = order, ms

    values = {}
    for key in scenarios:
        for app in PROGRAMS:
            samples = [runs.get((key, n, app)) for n in range(1, 7)]
            if None in samples:
                raise ValueError(f"Rodadas incompletas em {key} / {app}")
            order, times = zip(*samples)
            if order[0] == order[1] or order != order[:2] * 3:
                raise ValueError(f"Ordem sem alternância em {key} / {app}")
            values[key, app] = median(times)
        if runs[key, 1, PROGRAMS[0]][0] == runs[key, 1, PROGRAMS[1]][0]:
            raise ValueError(f"Ordem repetida em {key}")
    return values


def chart(values, pt, *, small_only=False):
    def number(value, places=1):
        result = f"{value:,.{places}f}"
        if places == 1:
            result = result.removesuffix(".0")
        return result.translate(str.maketrans(".,", ",.")) if pt else result

    title = ("Cópia no macOS" if pt else "Copying on macOS") + "  ·  GT Files 0.0.14 × Finder"
    subtitle = ("Mediana de 6 rodadas em ordem alternada. Cada par de barras tem escala própria. Menor é melhor."
                if pt else "Median of 6 rounds in alternating order. Each pair of bars has its own scale. Lower is better.")
    height = 406 if small_only else 590
    if small_only:
        title = ("10.000 arquivos de 4 KiB no macOS" if pt else "10,000 files of 4 KiB on macOS") + "  ·  GT Files × Finder"
        subtitle = ("Mediana de 6 rodadas alternadas. Todas as barras usam a mesma escala. Menor é melhor."
                    if pt else "Median of 6 alternating rounds. All bars share the same scale. Lower is better.")
    groups = (("Mesmo volume APFS", "Entre volumes APFS · destino em imagem de disco local")
              if pt else ("Same APFS volume", "Across APFS volumes · destination on a local disk image"))
    sizes = ((("10.000 arquivos", "4 KiB cada"), ("1 arquivo", "1 GiB")) if pt else
             (("10,000 files", "4 KiB each"), ("1 file", "1 GiB")))
    svg = [
        f'<svg xmlns="http://www.w3.org/2000/svg" width="1040" height="{height}" viewBox="0 0 1040 {height}" '
        'font-family="Segoe UI, Inter, Noto Sans, sans-serif" role="img" aria-labelledby="title desc">',
        f'<title id="title">{escape(title)}</title>',
        f'<desc id="desc">{escape(subtitle)}</desc>',
        f'<rect width="1040" height="{height}" fill="#fff"/>',
    ]

    def text(x, y, label, size=16, weight=400, color="#172a40", anchor="start"):
        svg.append(f'<text x="{x}" y="{y}" font-size="{size}" font-weight="{weight}" '
                   f'fill="{color}" text-anchor="{anchor}">{escape(label)}</text>')

    text(28, 38, title, 25, 700)
    text(28, 67, subtitle, color="#47596c")
    for group, heading in enumerate(groups):
        top = 88 + group * (138 if small_only else 230)
        svg.append(f'<rect x="20" y="{top}" width="1000" height="38" rx="5" fill="#edf3f9"/>')
        text(32, top + 25, heading, 17, 700)
        text(826, top + 25, "Mediana" if pt else "Median", 15, 600, anchor="end")
        text(928, top + 25, "Vantagem" if pt else "Speedup", 15, 600, anchor="middle")
        svg.append(f'<path d="M32 {top + 130}h976" stroke="#dfe7f0"/>')
        for row, (count, size) in enumerate(sizes[:1] if small_only else sizes):
            key = SCENARIOS[group * 2 + row]
            times = [values[key, app] for app in PROGRAMS]
            y = top + 84 + row * 92
            text(32, y - 3, count, 18, 600)
            text(32, y + 20, size, color="#47596c")
            for app, color, ms, center in zip(PROGRAMS, COLORS, times, (y - 15, y + 15)):
                text(290, center + 6, app, 16, 600, color, "end")
                width = 382 * ms / (max(values.values()) if small_only else max(times))
                svg.append(f'<rect x="306" y="{center - 9}" width="{width:.2f}" height="18" '
                           f'rx="3" fill="{color}"/>')
                text(826, center + 6, f"{number(ms)} ms", 17, 600, anchor="end")
            if times[0] == times[1]:
                text(928, y + 6, "Empate" if pt else "Tie", 17, 600, anchor="middle")
            else:
                winner = times.index(min(times))
                ratio = max(times) / min(times)
                factor = number(ratio, 2) if ratio >= 1.005 else "< " + number(1.01, 2)
                text(928, y - 2, f"{factor}×", 24, 700, COLORS[winner], "middle")
                text(928, y + 21, PROGRAMS[winner], 16, 600, COLORS[winner], "middle")

    svg.append(f'<path d="M28 {height-42}h984" stroke="#cdd9e5"/>')
    text(28, height - 15, "VM · macOS Sonoma 14.8.9 · 8 vCPUs · 8 GiB RAM", 15, color="#47596c")
    formula = "Vantagem = maior mediana ÷ menor mediana" if pt else "Speedup = longer median ÷ shorter median"
    text(1012, height - 15, formula, 15, color="#47596c", anchor="end")
    return "\n".join([*svg, "</svg>", ""])


def search_medians(path):
    apps = ("GT Files", "Spotlight")
    runs = {}
    with path.open(encoding="utf-8-sig", newline="") as stream:
        for row in csv.DictReader(stream):
            app = row["program"]
            n, order, us = (int(row[f]) for f in ("round", "order", "time_us"))
            if (app not in apps or not 1 <= n <= 6 or order not in (1, 2)
                    or app != apps[(n + order) % 2] or (app, n) in runs or us <= 0
                    or (row["files"], row["hits"], row["verified"]) != ("10000", "100", "OK")):
                raise ValueError(f"Medição inválida em {path}: {row}")
            runs[app, n] = us
    if len(runs) != 12:
        raise ValueError("A busca precisa de seis pares de medições")
    return [median(runs[app, n] for n in range(1, 7)) / 1000 for app in apps]


def search_chart(times, pt):
    title = "Busca por conteúdo no macOS" if pt else "Content search on macOS"
    subtitle = ("10.000 arquivos de texto de 4 KiB · 100 resultados idênticos · Mediana de 6 rodadas"
                if pt else "10,000 text files of 4 KiB each · 100 identical results · Median of 6 rounds")
    notes = ("Leitura direta", "Índice pronto") if pt else ("Direct scan", "Existing index")
    footer = ("Tempo dos comandos, incluindo a inicialização. A criação do índice e a interface do Finder ficam de fora."
              if pt else "Command times include startup. Index creation and the Finder interface are excluded.")
    return bar_chart(times, pt, apps=("GT Files", "Spotlight"), title=title + " · GT Files × Spotlight",
                     subtitle=subtitle, footer=footer, notes=notes)


def bar_chart(times, pt, apps, title, subtitle, footer, notes=None):
    svg = [
        '<svg xmlns="http://www.w3.org/2000/svg" width="1040" height="252" viewBox="0 0 1040 252" '
        'font-family="Segoe UI, Inter, Noto Sans, sans-serif" role="img" aria-labelledby="title desc">',
        f'<title id="title">{title}</title><desc id="desc">{subtitle}. {footer}</desc>',
        '<rect width="1040" height="252" fill="#fff"/>',
        f'<text x="28" y="38" font-size="25" font-weight="700" fill="#172a40">{title}</text>',
        f'<text x="28" y="67" font-size="16" fill="#47596c">{subtitle}</text>',
    ]
    for i, (app, ms, color, y) in enumerate(zip(apps, times, COLORS, (112, 170))):
        number = f"{ms:.2f}" if notes else f"{ms:g}"
        number = number.replace(".", "," if pt else ".")
        label_y = y - 2 if notes else y + 7
        svg.append(f'<text x="28" y="{label_y}" font-size="18" font-weight="700" fill="{color}">{app}</text>')
        if notes:
            svg.append(f'<text x="28" y="{y+18}" font-size="15" fill="#47596c">{notes[i]}</text>')
        svg.extend([
            f'<rect x="206" y="{y-11}" width="{636 * ms / max(times):.2f}" height="26" rx="4" fill="{color}"/>',
            f'<text x="1012" y="{y+8}" text-anchor="end" font-size="19" font-weight="600" fill="#172a40">{number} ms</text>',
        ])
    svg.extend(['<path d="M28 208h984" stroke="#cdd9e5"/>',
                f'<text x="28" y="235" font-size="15" fill="#47596c">{footer}</text>', "</svg>", ""])
    return "\n".join(svg)


def large_copy_chart(values, pt):
    title = ("1 GiB entre volumes APFS" if pt else "1 GiB across APFS volumes")
    title += "  ·  GT Files 0.0.14 × Finder"
    subtitle = ("Sonoma 14.8.9 em VM Intel · Mediana de 6 rodadas alternadas · Menor é melhor"
                if pt else "Sonoma 14.8.9 on an Intel VM · Median of 6 alternating rounds · Lower is better")
    note = ("Imagem APFS no mesmo disco virtual. O SHA-256 foi verificado fora do tempo de cópia."
            if pt else "APFS disk image on the same virtual drive. SHA-256 verification ran outside the timer.")
    return bar_chart([values["cross-large", p] for p in PROGRAMS], pt, PROGRAMS, title, subtitle, note)


if __name__ == "__main__":
    medians = read_medians(DIRECTORY / "macos.csv")
    search = search_medians(DIRECTORY / "macos-search.csv")
    small = read_medians(DIRECTORY / "macos-small.csv", ("small", "cross-small"))
    large = read_medians(DIRECTORY / "macos-large.csv", ("cross-large",))
    for language in ("en", "pt"):
        (DIRECTORY / f"macos-small-{language}.svg").write_text(
            chart(small, language == "pt", small_only=True), encoding="utf-8")
        (DIRECTORY / f"macos-large-{language}.svg").write_text(
            large_copy_chart(large, language == "pt"), encoding="utf-8")
        (DIRECTORY / f"macos-{language}.svg").write_text(chart(medians, language == "pt"), encoding="utf-8")
        (DIRECTORY / f"macos-search-{language}.svg").write_text(
            search_chart(search, language == "pt"), encoding="utf-8")
