"""Build the two README figures from published summaries, with no chart dependencies."""

import csv
from html import escape
from pathlib import Path

ROOT = Path(__file__).resolve().parent
GRAY = "#98A1B5"
INK = "#ECEFF5"
BLUE = "#9DB8FF"
RULE = "#2E3648"


def read(name):
    with (ROOT / name).open(encoding="utf8") as f:
        return list(csv.DictReader(f))


def chart(ko):
    title = (
        "위키 규모별 검색 시간과 읽기 비용"
        if ko
        else "Search time and reading cost by wiki size"
    )
    caption = (
        "막대는 각 기준 대비 감소율입니다. 검색 시간과 읽기 비용은 별도로 측정했습니다."
        if ko
        else "Bars show the percentage saved from each baseline. Latency and reading depth were measured separately."
    )
    buf = [
        '<svg xmlns="http://www.w3.org/2000/svg" width="1000" height="470" viewBox="0 0 1000 470" role="img" aria-labelledby="title desc">',
        f'<title id="title">{title}</title>',
        f'<desc id="desc">{caption}</desc>',
        '<rect width="1000" height="470" fill="#0D1017" rx="14"/>',
        '<g font-family="IBM Plex Sans KR, Segoe UI, sans-serif" style="font-variant-numeric:tabular-nums">',
    ]

    def text(x, y, msg, size=17, color=INK, bold=400, anchor="start"):
        buf.append(
            f'<text x="{x}" y="{y}" font-size="{size}" font-weight="{bold}" text-anchor="{anchor}" fill="{color}">{escape(msg)}</text>'
        )

    def meter(x, y, a, b, precision):
        reduction = 1 - b / a
        if not 0 <= reduction <= 1:
            raise ValueError("Revisit the figure when a comparison regresses")
        for width, color in [(350, RULE), (round(350 * reduction, 2), BLUE)]:
            buf.append(
                f'<rect x="{x}" y="{y + 11}" width="{width}" height="6" rx="3" fill="{color}"/>'
            )
        text(x, y, f"{a:,.{precision}f}  →  {b:,.{precision}f}", 20)
        text(x + 350, y, f"−{reduction:.1%}", 18, BLUE, 600, "end")

    text(28, 42, title, 25, INK, 600)
    text(
        972,
        41,
        "MIRACL · 한국어 213문항" if ko else "MIRACL · 213 Korean queries",
        16,
        GRAY,
        400,
        "end",
    )
    text(28, 94, "문서 수" if ko else "Passages", 17, GRAY)
    text(
        182,
        83,
        "BM25 검색 중앙값 · ms" if ko else "Median BM25 latency · ms",
        18,
        INK,
        600,
    )
    text(
        182,
        106,
        "기존 빌드 → 최적화 빌드" if ko else "Previous build → optimized build",
        15,
        GRAY,
    )
    text(622, 83, "응답 JSON 토큰 합계" if ko else "Total JSON tokens", 18, INK, 600)
    text(
        622,
        106,
        "본문 3개 → 제목 3개와 첫 본문"
        if ko
        else "Three bodies → titles and first body",
        15,
        GRAY,
    )
    lex = [r for r in read("followup/lexical.csv") if r["limit"] == "3"]
    levels = {
        (r["size"], r["method"]): int(r["json_tokens_total"])
        for r in read("scale/levels-summary.csv")
    }
    assert len(lex) == 5
    for i, r in enumerate(lex):
        y = 153 + i * 60
        size = r["size"]
        text(28, y + 5, f"{int(r['passages']):,}", 20, INK, 600)
        meter(182, y, float(r["before_p50_ms"]), float(r["after_p50_ms"]), 2)
        meter(622, y, levels[size, "all"], levels[size, "titles_open"], 0)
    buf.append(f'<path d="M28 123H972 M28 427H972" stroke="{RULE}"/>')
    text(28, 455, caption, 15, GRAY)
    buf.append("</g></svg>")
    target = ROOT / "followup" / ("scale-ko.svg" if ko else "scale.svg")
    target.write_text("\n".join(buf) + "\n", encoding="utf8", newline="\n")


if __name__ == "__main__":
    chart(False)
    chart(True)
