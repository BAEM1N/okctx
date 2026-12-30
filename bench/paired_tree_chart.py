"""Draw the measured first page of each tree. Both y axes are logarithmic."""

from html import escape
from math import log10
from pathlib import Path

from paired_chart import rows


def draw(root, ko):
    def t(en, kr):
        return kr if ko else en

    series = {}
    for r in rows(root / "tree-summary.csv"):
        if r["topic"] != "root":
            continue
        series.setdefault(int(r["documents"]), {})[r["arm"]] = r
    sizes = sorted(series)
    if len(sizes) != 5 or any(
        set(arm) != {"before", "after"} for arm in series.values()
    ):
        raise ValueError("Expected paired root pages at five sizes")
    title = t("Open eight entries at the root", "루트에서 첫 8개 항목을 열 때")
    subtitle = t(
        "Warm index · 10 reads per build and size · both vertical scales are logarithmic",
        "색인 준비 후 각 조건에서 10회 조회 · 두 세로축 모두 로그 눈금",
    )
    before = t("Materialize all entries", "전체 항목 읽기")
    after = t("Read one page", "페이지 단위 읽기")
    end = series[sizes[-1]]
    desc = (
        t(
            "First page in a stream. At the largest size, before and after in milliseconds",
            "스트림에서 첫 페이지를 반복 조회한 결과. 최대 규모에서 변경 전후 응답 시간(ms)",
        )
        + " "
        + " → ".join(f"{float(end[k]['p50_ms']):,.2f}" for k in ("before", "after"))
    )
    ink, muted, accent, grey = "#ECEFF5", "#98A1B5", "#9DB8FF", "#C2C8D3"
    out = [
        '<svg xmlns="http://www.w3.org/2000/svg" width="1040" height="616" viewBox="0 0 1040 616" role="img" aria-labelledby="title desc">',
        f'<title id="title">{escape(title)}</title><desc id="desc">{escape(desc)}</desc>',
        '<rect width="1040" height="616" rx="14" fill="#0D1017"/>',
        '<g font-family="IBM Plex Sans KR, Segoe UI, sans-serif" style="font-variant-numeric:tabular-nums">',
    ]

    def text(x, y, s, color=ink, size=17, weight=400, align="start"):
        out.append(
            f'<text x="{x:.2f}" y="{y:.2f}" font-size="{size}" font-weight="{weight}" fill="{color}" text-anchor="{align}">{escape(str(s))}</text>'
        )

    def line(x, y, u, v, color, width=1, dash="none"):
        out.append(
            f'<line x1="{x:.2f}" y1="{y:.2f}" x2="{u:.2f}" y2="{v:.2f}" stroke="{color}" stroke-width="{width}" stroke-dasharray="{dash}"/>'
        )

    text(32, 42, title, size=27, weight=600)
    text(32, 73, subtitle, muted)
    for pos, label, c, dash in [
        (32, before, grey, "7 5"),
        (345, after, accent, "none"),
    ]:
        line(pos, 108, pos + 40, 108, c, 3, dash)
        text(pos + 54, 114, label, c, 18, 600)

    def x(i):
        return 129 + 170 * i

    axes = [
        (
            "p50_ms",
            t("Median time · ms", "중앙 응답 시간 · ms"),
            1,
            [0.1, 1, 10, 100, 1000, 10000],
            170,
            350,
        ),
        (
            "max_peak_kib",
            t("Process peak RSS · MiB", "프로세스 최대 RSS · MiB"),
            1024,
            [10, 100, 1000, 10000],
            414,
            531,
        ),
    ]
    for key, label, scale, ticks, top, bottom in axes:

        def y(v):
            return bottom - (log10(v) - log10(ticks[0])) / (
                log10(ticks[-1]) - log10(ticks[0])
            ) * (bottom - top)

        text(32, top - 20, label, ink, 18, 600)
        for tick in ticks:
            text(x(0) - 27, y(tick) + 5, f"{tick:,}", muted, 15, align="end")
            line(x(0) - 10, y(tick), x(4) + 5, y(tick), "#30394A")
        for arm, c, dash in [("before", grey, "7 5"), ("after", accent, "none")]:
            vals = [float(series[n][arm][key]) / scale for n in sizes]
            if min(vals) < ticks[0] or max(vals) > ticks[-1]:
                raise ValueError("Value outside axis")
            for i in range(1, len(vals)):
                line(x(i - 1), y(vals[i - 1]), x(i), y(vals[i]), c, 3, dash)
            for i, v in enumerate(vals):
                if arm == "after":
                    out.append(
                        f'<circle cx="{x(i)}" cy="{y(v):.2f}" r="5" fill="{c}"/>'
                    )
                else:
                    out.append(
                        f'<rect x="{x(i) - 4.5}" y="{y(v) - 4.5:.2f}" width="9" height="9" fill="{c}"/>'
                    )
            unit = "ms" if scale == 1 else "MiB"
            text(x(4) + 26, y(vals[-1]) + 7, f"{vals[-1]:,.2f} {unit}", c, 19, 600)
    for i, n in enumerate(sizes):
        text(x(i), 567, f"{n:,}", ink, 17, align="middle")
    text(
        32,
        599,
        t(
            "Documents · categories spaced evenly · both builds returned the same bytes",
            "문서 수 · 가로축은 규모별 등간격 · 각 규모에서 두 버전의 응답 일치",
        ),
        muted,
        16,
    )
    out.extend(["</g>", "</svg>"])
    (root / ("tree-ko.svg" if ko else "tree.svg")).write_text(
        "\n".join(out) + "\n", encoding="utf8"
    )


if __name__ == "__main__":
    for lang in (False, True):
        draw(Path(__file__).resolve().parent / "results", lang)
