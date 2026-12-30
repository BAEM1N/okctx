"""Render a standalone, labeled bilingual figure from released aggregates."""

import csv
from html import escape
from pathlib import Path


def rows(path):
    with path.open(encoding="utf8", newline="") as src:
        return list(csv.DictReader(src))


def draw(root, ko=False):
    starts = rows(root / "startup.csv")
    reuse = rows(root / "reuse.csv")

    def pick(src, series, key, phase=None):
        pair = {
            r["arm"]: float(r[key])
            for r in src
            if r["series"] == series and r.get("phase") == phase
        }
        return pair["before"], pair["after"]

    def t(en, kr):
        return kr if ko else en

    title = t("Where local embedding gets faster", "로컬 임베딩, 어느 구간이 빨라졌나")
    caption = t(
        "Bars compare the same workload. Each gray bar is its own baseline.",
        "각 행의 회색 막대를 기준으로 같은 작업에 걸린 시간을 비교했습니다.",
    )
    muted = "#98A1B5"
    main = "#ECEFF5"
    accent = "#9DB8FF"
    svg = [
        '<svg xmlns="http://www.w3.org/2000/svg" width="1040" height="525" viewBox="0 0 1040 525" role="img" aria-labelledby="title desc">',
        f'<title id="title">{title}</title>',
        f'<desc id="desc">{caption}</desc>',
        '<rect width="1040" height="525" fill="#0D1017" rx="14"/>',
        '<g font-family="IBM Plex Sans KR, Segoe UI, sans-serif" style="font-variant-numeric:tabular-nums">',
    ]

    def text(label, x, y, sz=17, color=main, anchor="start", w=400):
        svg.append(
            f'<text x="{x}" y="{y}" fill="{color}" font-size="{sz}" font-weight="{w}" text-anchor="{anchor}">{escape(label)}</text>'
        )

    text(title, 32, 43, 26, w=600)
    text(caption, 32, 74, 17, muted)
    for x, s in [
        (32, t("Workload", "실험 조건")),
        (411, t("Time relative to baseline", "기준 대비 소요 시간")),
        (812, t("Before", "기존")),
        (915, t("After", "변경 후")),
        (1006, t("Change", "증감")),
    ]:
        text(s, x, 116, 15, muted, "start" if x < 700 else "end", 500)
    data = [
        (
            t("Qwen · first search, new documents", "Qwen · 새 문서에서 첫 검색"),
            t("24 processes, 9 new vectors per request", "24쌍, 요청당 새 벡터 9개"),
            pick(starts, "first", "p50_ms"),
            1000,
        ),
        (
            t(
                "Qwen · first search, indexed documents",
                "Qwen · 문서 임베딩 후 첫 검색",
            ),
            t("24 processes, only the question is new", "24쌍, 질문 벡터만 새로 생성"),
            pick(starts, "ready", "p50_ms"),
            1000,
        ),
        (
            t("Gemma · first pass", "Gemma · 첫 회차"),
            t(
                "4 streams of 64 with document vectors ready",
                "문서 벡터 준비 후 64개씩 4회",
            ),
            pick(reuse, "gemma", "sum_s", "initial"),
            1,
        ),
        (
            t("Gemma · repeat queries", "Gemma · 같은 질문 재검색"),
            t(
                "4 new streams of 64 repeated questions",
                "새 스트림에서 같은 64개씩 4회",
            ),
            pick(reuse, "gemma", "sum_s", "repeat"),
            1,
        ),
        (
            t("Qwen · repeat queries", "Qwen · 같은 질문 재검색"),
            t(
                "2 new streams of 32 repeated questions",
                "새 스트림에서 같은 32개씩 2회",
            ),
            pick(reuse, "qwen", "sum_s", "repeat"),
            1,
        ),
    ]
    for j, (name, notes, pair, scale) in enumerate(data):
        x, y = 411, 150 + j * 66
        a, b = pair
        pct = 100 * (b / a - 1)
        svg.append(f'<path stroke="#2E3648" d="M32 {y - 21}H1006"/>')
        text(name, 32, y + 3, 17, w=500)
        text(notes, 32, y + 25, 15, muted)
        for k, (weight, fill) in enumerate([(1, muted), (b / a, accent)]):
            svg.append(
                f'<rect x="{x}" y="{y - 8 + 16 * k}" width="{280 * weight:.2f}" height="9" rx="1" fill="{fill}"/>'
            )
        text(f"{a / scale:.2f} s", 812, y + 12, 17, main, "end")
        text(f"{b / scale:.2f} s", 915, y + 12, 17, accent, "end", 600)
        text(f"{pct:+.1f}%", 1006, y + 12, 17, accent if pct < 0 else main, "end", 500)
    text(
        t(
            "First searches show median process time. Stream rows show cumulative time across all requests.",
            "첫 검색은 프로세스 실행 시간 중앙값, 스트림 실험은 해당 요청 전체의 누적 시간입니다.",
        ),
        32,
        480,
        16,
        muted,
    )
    text(
        t(
            "Linux x86-64 · 2 CPU threads · equal JSON within every pair · OS page cache retained",
            "Linux x86-64 · CPU 스레드 2개 · 모든 쌍의 JSON 일치 · 운영체제 파일 캐시 유지",
        ),
        32,
        504,
        15,
        muted,
    )
    svg.append("</g></svg>")
    (root / ("local-ko.svg" if ko else "local.svg")).write_text(
        "\n".join(svg) + "\n", encoding="utf8"
    )


if __name__ == "__main__":
    for ko in [False, True]:
        draw(Path(__file__).resolve().parent / "results", ko)
