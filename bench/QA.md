# Retrieval, evidence and answer quality

[English overview](../README.md#evaluation) · [한국어 요약](../README.ko.md#평가) · [Traces](qa/) · [Offline report](qa_report.py)

## Rust maintenance pilot

[Task harness](dev_tasks.py) · [Measurements](dev-tasks.csv)

From a full Git clone with Rust and Python on PATH, run `python bench/dev_tasks.py target/release/okctx target/dev-tasks.csv` to verify the mutation tests locally. Add --live to send the public tasks to the configured omp model. The Windows pilot used omp with DeepSeek V4.1 Flash Eco. The published baseline is 2f59bab. The script reads that Git revision for the Rust snippets and three background guides.

We masked one fragment in each task covering Markdown indentation, stable tie-breaking, code length and comparison delimiters. Four prewritten alternatives per task were compiled and tested with rustc. Exactly one passed each task. The model chose a letter. No generated code ran. Author-written contracts and handoffs describe the intended behavior. The all-notes arm received the three guides, four contracts and four handoffs. Staged retrieval matched the goal by title and read the linked contract through session start, inspect, outline and section. The model saw all four JSON responses. Local embeddings and remote routing were off.

The 12 calls were shuffled with seed 42. Timing sums measured lookup and generation per case and excludes setup, test compilation and note authoring. Model tokens include cached and output tokens. The four cases were selected by the authors. The pilot tests constrained patch selection with scripted retrieval. It does not measure autonomous editing, long-term knowledge maintenance or cross-provider handoffs.

## What we tested

- From [KorQuAD v1.0 dev](https://korquad.github.io/dataset/KorQuAD_v1.0_dev.json), choose one question per article with Python random seed 42 and shuffle the 140 cases. Index all 964 paragraphs. Add 9,251 distractors from [Ko-StrategyQA](https://huggingface.co/datasets/taeminlee/Ko-StrategyQA) for a 10,215-page test. This is a reconstructed Korean Wikipedia collection. No live production wiki or user notes were read. Results describe a development sample, not official benchmark scores.
- Each Markdown page has an opaque ID, source title, first 160 characters as description and original passage. Gold IDs, reference answers and questions stay outside the index. A hit means the labeled paragraph appeared. Alternative valid passages do not earn credit. The larger collection reuses the same questions. Do not add these sample sizes together.
- External comparisons on Windows use [rank-bm25](https://github.com/dorianbrown/rank_bm25) with Unicode word runs or [Kiwi](https://github.com/bab2min/kiwipiepy) forms tagged N, V, SL, SN or XR, plus in-memory SQLite FTS5 with trigram OR. All use title and description. okctx also scores path and type in its lexical field weights. These are end-to-end method comparisons, not isolated tokenizer effects.
- okctx runs on an Apple M1 with 8 GB memory, CPU EmbeddingGemma 2, two threads, precomputed page vectors and one process per arm. Snapshot the fixture DB, clear query vectors in the private copy and warm up once per mode. Time each request through decoded shortlist over pipes. External timings cover in-process lookup. Machine load varied and the smaller run overlapped the larger index build. Compare ranks across systems, not raw speed. Median and nearest-rank p95 exclude initial indexing. The fixtures were indexed using a debug build on the same host. The smaller cascade run predates its SQLite shortlist shortcut.
- Request eight results. HNSW proposes 64 candidates, hybrid also includes strong lexical candidates. Exact uses full cosine scoring. Cascade computes cosine only for up to 32 positive BM25 candidates here. RRF uses k=60. Adaptive selects the local retrieval mode. Auto further stops at a semantic score gap of 0.04 among the first three. Judge and auto are evaluated on delivered bodies, with no Hit@8. Tokens3 sums Qwen tokenizer counts for each returned Markdown body up to the first three, without JSON or special tokens.

## Scaling the corpus

On [10,215 pages](qa/large.csv) hybrid retrieved the target first on 103 questions and in the first three on 118. Cascade reached 99 and 117 in 143.93 ms median versus 176.68 ms for hybrid. HNSW and full cosine agreed on the first result for 139 of 140 queries. HNSW lost one top-three hit and took 174.29 ms versus 296.25 ms. Adaptive auto kept 114 target passages while reducing the first response from 420 to 274 bodies across all questions. All adaptive routes on both collections selected semantic search. This does not demonstrate a routing benefit. Replaying the previous and revised Jev choices against this collection changed Hit@1 from 88 to 100 and Hit@3 from 109 to 116.

Building the larger index with an existing small-corpus cache took 28 min 22 s on the Mac, including 9,251 new embeddings and a graph build in a debug binary with four threads. Treat this as a setup observation. The release search medians exclude this cost.

## First use and repeated queries

[Startup measurements](qa/startup.csv) compare commit 4e32ee2 and this build on the Mac. Use four threads, two pre-embedded project documents and ten distinct uncached questions per arm. Each arm has a separate cache. Check every result for equality. New-process medians were 778.0 and 775.3 ms. The first streaming call took 748.5 ms and the next nine had a median of 145.5 ms. This measures process and model setup with warm OS file caches. There is no convincing improvement for one-off queries. Keep stdin open for related work, then close it to release memory.

## Jev routing and sufficiency

[Previous](qa/route-old.csv) and [revised](qa/route-new.csv) are independent live decisions via LiteLLM, each with 140 calls. Replaying the chosen modes against the same top-three rankings isolates routing from variable model latency. The new prompt distinguishes standalone keywords from named-entity questions. It chose hybrid 125 times, BM25 13 times and semantic twice. With a 0.75 threshold and BM25 fallback the small-set Hit@1 / Hit@3 changed from 97 / 116 to 106 / 121. Fixed hybrid got 107 / 122. Median router-only latency was 335 vs 273 ms on separate runs. This difference can reflect gateway load. These cases informed the revision and are not a held-out validation.

A separate live experiment applied Jev to the leading passage of each BM25 result. It stopped early on 89 questions. Passages sent fell from 420 to 242 while gold coverage fell from 115 to 111. Median command time including the gateway was 374 ms. A remote stop decision can cost more time than simply including another local page. Keep it opt-in. Only the explicit evidence flag sends an excerpt.

In a [new pass](qa/route-fresh.csv) and [immediate repeat](qa/route-replay.csv), SQLite served 140 of 140 repeated decisions with identical modes and limits. Median router time fell from 308.5 to 22 ms, excluding process launch and retrieval. Unseen questions still require live calls unless handled locally.

## Answer generation

| Method | EM /24 | Mean char F1 | Total tokens | Generation s p50 | Generation s sum |
|---|---:|---:|---:|---:|---:|
| adaptive | 17 | 0.812 | 40,931 | 5.47 | 145.79 |
| adaptive_auto | 16 | 0.770 | 30,738 | 7.93 | 290.14 |
| bm25 | 18 | 0.778 | 46,727 | 8.43 | 302.40 |
| bm25_jev | 16 | 0.750 | 37,223 | 6.42 | 259.90 |
| bm25_kiwi | 16 | 0.801 | 44,064 | 5.91 | 203.26 |
| cascade | 18 | 0.844 | 43,972 | 7.85 | 229.53 |
| closed | 7 | 0.503 | 48,077 | 12.33 | 557.82 |
| hybrid | 16 | 0.790 | 43,708 | 6.55 | 195.62 |

The first 24 shuffled cases were evaluated with omp 19.6.1 and DeepSeek V4.1 Flash Eco. Each fresh invocation receives the question with up to three retrieved bodies, or no bodies for closed-book generation. No gold, IDs, tools or project instructions are provided. Fixed retrieval results allow replay independent of model availability. Exact match ignores case, punctuation and whitespace after NFC normalization. Character F1 uses multiset overlap against the best reference. These are short-answer metrics. They cannot establish grounding or factual correctness of longer explanations.

Total model tokens include input, cache reads and writes, and generated tokens, including reasoning reported by the provider. The judge is a separate service and its token usage is unavailable. Timings cover omp launch through exit on Windows, including network latency. The combined estimate adds recorded retrieval time for each case before taking the median. It excludes orchestration and is not a single-machine wall-clock measurement. Batches ran at different times, with overlapping jobs and variable gateway load. The logs contain completed calls only. A closed-book timeout at 120 s was retried with a 300 s limit and failed launches were resumed. Failed attempts are excluded from latency and cost totals. No response text is published.

## Multi-hop evidence

[MuSiQue answerable dev](https://github.com/StonyBrookNLP/musique) supplies 40 questions each for two, three and four hops, sampled with seed 42. Pool and deduplicate by title and paragraph to get 1,922 pages. Create 2,044 links from mentions of other document titles, with no use of answer or supporting labels. This is an inferred graph. It does not reproduce Wikipedia's original links. Count distinct labeled paragraphs actually returned in the first five bodies. Tokens here cover serialized JSON, excluding the trailing newline. Use Windows BM25 in stream mode.

| Link depth | Any support /120 | At least two | All required | Tokens p50 | ms p50 |
|---|---:|---:|---:|---:|---:|
| Off | 100 | 28 | 6 | 682.5 | 19.56 |
| 1 | 97 | 42 | 17 | 752 | 14.84 |
| 2 | 92 | 38 | 15 | 813.5 | 21.27 |

One hop improved full coverage while displacing some individually relevant documents. The sample does not demonstrate a speedup or measure multi-hop answer accuracy.

## Reproduce

Run from the source root. Use Python 3.12 for preprocessing. Install both local models and build a release binary with the CPU runtime beside it. Set OKCTX_MODELS to the directory containing gemma and qwen. Supply the downloaded source files in target. Do not commit downloaded documents, raw responses or gateway settings.

```sh
python -m pip install kiwipiepy==0.26.0 rank-bm25==0.2.2 tokenizers==0.22.2
python bench/qa_fixture.py target/korquad.json target/kq
python bench/qa_fixture.py target/korquad.json target/large --extra target/corpus.jsonl
exe=target/release/okctx
tok="$OKCTX_MODELS/qwen/tokenizer.json"
for root in target/kq target/large
do
  python bench/qa_run.py "$root" "$root-ext.csv"
  OKCTX_CONFIG="$root/cfg" OKCTX_PROJECT="$root/wiki" OKCTX_CACHE="$root/cache" "$exe" search 한국어 --mode adaptive --scope project --decision off --compact
  python bench/qa_run.py "$root" "$root-trial.csv" --exe "$exe" --modes adaptive bm25 semantic hybrid rrf cascade exact adaptive_auto
  python bench/qa_pack.py "$root" "$tok" "$root-packed.csv" "$root-trial.csv" "$root-ext.csv"
done
python bench/qa_links.py target/musique_ans_v1.0_dev.jsonl "$exe" "$tok" target/links.csv
python bench/qa_startup.py target/kq path/to/previous/okctx "$exe" target/startup.csv
python bench/qa_report.py
```

The offline report reads the published files in bench/qa. For a fresh comparison use a separate checkout, replace its kq.csv and large.csv with the packed files, append the judge input at packing time if used and omit stale answer or route CSVs. The following calls send public data to external services. Supply a trusted gateway and configure omp's default model beforehand.

```sh
python bench/qa_route.py target/kq "$exe" target/route.csv --live --replay target/replay.csv
python bench/qa_judge.py target/kq "$exe" target/judge.csv --send-public-passages
python bench/qa_answer.py target/kq target/answers.csv target/kq-ext.csv target/kq-trial.csv target/judge.csv --live --n 24 --modes closed bm25_kiwi bm25 adaptive hybrid bm25_jev adaptive_auto cascade
```

Input SHA-256 values for Ko-StrategyQA corpus.jsonl and MuSiQue answerable dev are respectively `c02b601c6cb2541dd16f06a12f2e9ef6366531f2e8b8a8f9ac3009b3939969c3` and `15fa63794d18a94ce12411aca6e2327e65b6e83b0b1490efab3f1962e48abf3b`. The fixture script checks the KorQuAD hash.

## Next experiment with a small local router

On 964 pages, 87 of 140 questions had the correct first hit for all three Jev routes. Only seven had a unique successful route. Even with gold knowledge a selector could recover just 113 at rank one and 124 at rank three. Prefer a low-cost tied route and improve the candidate pool for shared misses.

Start with a simple feature classifier, then compare a quantized 0.xB model on CPU. Use separate, licensed training queries and hold out entire articles, repositories and near-duplicate query families. Freeze these evaluation cases. Label each allowed route from measured support, answer correctness, tokens and elapsed time. Keep equivalent routes tied and abstain when none recover evidence. Compare with fixed hybrid and the current local rules under a predeclared latency budget, including cold start and peak memory. Train routing and the decision to stop reading as distinct tasks.

Codex or Claude Code annotations are a possible secondary signal only for authorized material whose terms permit the intended use. Record provenance, permission, model/version and disagreement. Request structured choices only, never hidden reasoning, credentials or private session logs. No teacher traces were collected and no model was fine-tuned here.
