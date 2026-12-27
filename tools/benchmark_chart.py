"""Render README charts from the paired warm-search benchmark. Standard library only."""

import csv
from pathlib import Path
from statistics import median
from xml.sax.saxutils import escape

root = Path(__file__).resolve().parents[1]
with (root / "bench/speed.csv").open(encoding="utf8") as file:
    data = list(csv.DictReader(file))


def render(ko):
    def label(en, kr):
        return kr if ko else en

    title = label(
        "How search scales with wiki size", "위키 크기별 검색 시간과 응답 토큰"
    )
    blue, muted, ink = "#9DB8FF", "#98A1B5", "#ECEFF5"
    page = [
        '<svg xmlns="http://www.w3.org/2000/svg" width="960" height="390" viewBox="0 0 960 390" role="img">',
        f"<title>{title}</title>",
        '<rect width="960" height="390" rx="14" fill="#0D1017"/>',
        '<g font-family="IBM Plex Sans KR, Segoe UI, sans-serif" style="font-variant-numeric:tabular-nums">',
    ]

    def text(x, y, s, size=17, color=ink, weight=400, anchor="start"):
        page.append(
            f'<text x="{x}" y="{y}" font-size="{size}" fill="{color}" font-weight="{weight}" text-anchor="{anchor}">{escape(str(s))}</text>'
        )

    text(32, 44, title, 25, ink, 700)
    text(928, 42, "MuSiQue   /   n = 300", 16, muted, 500, "end")
    text(32, 86, label("Wiki pages", "문서 수"), 17, muted)
    text(178, 86, label("Median BM25 time (ms)", "BM25 검색 중앙값 (ms)"), 17, muted)
    text(766, 86, label("Top 8 · tokens", "후보 8개 · 토큰"), 17, muted, 400, "end")
    text(928, 86, label("Hits @ 8", "근거 적중 @ 8"), 17, muted, 400, "end")
    for y in (103, 212, 321):
        page.append(f'<path d="M32 {y}H928" stroke="#2E3648"/>')
    for i, n in enumerate([3593, 17629]):
        cy = 159 + i * 109
        text(32, cy + 6, f"{n:,}", 23, ink, 600)
        for j, version in enumerate(["old", "new"]):
            rows = [r for r in data if int(r["pages"]) == n and r["version"] == version]
            assert len(rows) == 300
            ms = median(float(r["ms"]) for r in rows)
            color = [muted, blue][j]
            y = cy - 20 + j * 39
            width = ms * 0.92
            page.append(
                f'<rect x="178" y="{y - 10}" width="{width:.2f}" height="20" rx="3" fill="{color}"/>'
            )
            text(round(190 + width), y + 6, f"{ms:.2f}", 18, color, 600)
            text(
                766,
                y + 6,
                f"{median(int(r['tokens']) for r in rows):g}",
                19,
                color,
                600,
                "end",
            )
            hits = sum(int(r["found"]) > 0 for r in rows)
            text(928, y + 6, f"{hits} / 300", 18, color, 600, "end")
    for x, color, s in [
        (32, muted, label("Retokenize every search", "매번 토큰화")),
        (307, blue, label("Reuse SQLite index", "SQLite 역색인 재사용")),
    ]:
        page.append(
            f'<rect x="{x}" y="347" width="15" height="15" rx="3" fill="{color}"/>'
        )
        text(x + 25, 361, s, 17, color, 500)
    text(
        928,
        361,
        label("Windows x64  ·  warm cache", "Windows x64  ·  캐시 준비 후"),
        16,
        muted,
        400,
        "end",
    )
    page.extend(["</g>", "</svg>"])
    name = "wiki-ko.svg" if ko else "wiki.svg"
    (root / "bench" / name).write_text(
        "\n".join(page) + "\n", encoding="utf8", newline="\n"
    )


for korean in (False, True):
    render(korean)
