# Scale, reading depth and evidence selection

[English](../README.md#evaluation) · [한국어](../README.ko.md#평가)

CSV paths shown as `code` are relative to `bench/` in the [benchmark data ZIP](https://github.com/BAEM1N/okctx/releases/download/v0.4.0/okctx-benchmarks-20261230.zip).

> This first study used an earlier conditional policy, labeled `gated_v1` in the [follow-up evaluation](FOLLOWUP.md). The current `--evidence gated` protects near ties and skips judgment when link expansion is active. Replaying the current build measures the updated policy.

## 1. How much does the agent read?

We queried five nested Korean MIRACL collections. XS through L include all 503 positive passages for the 213 development questions. Seed 42 selects distractors. XL includes the entire Korean corpus. Each collection has its own SQLite index. Five Linux pods shared a node and disk with a 2 CPU and 4 GiB limit per worker. These runs overlapped, so treat latency differences as descriptive. The questions repeat across sizes.

| Passages | Titles | Titles then first | First only | Three bodies | Reduction | First index (s) |
|---:|---:|---:|---:|---:|---:|---:|
| 1,000 | 16,071 | 64,490 | 48,419 | 134,823 | 52.2% | 0.551 |
| 10,000 | 16,499 | 61,717 | 45,218 | 119,996 | 48.6% | 6.47 |
| 100,000 | 17,142 | 58,419 | 41,277 | 109,389 | 46.6% | 71.306 |
| 500,000 | 17,218 | 57,030 | 39,812 | 105,168 | 45.8% | 401.988 |
| 1,486,752 | 17,485 | 51,960 | 34,475 | 91,978 | 43.5% | 1441.303 |

Values count JSON tokens across all questions with a Qwen tokenizer. Reduction compares three titles followed by one ID read against three bodies. The simulation always opens the top result. If the agent knows it needs just one body, requesting it directly costs fewer tokens. Titles alone carry no evidence of answer correctness. The level measurements (`scale/levels-summary.csv`) rotate order after warmup with immutable streams. First search (`scale/index-summary.csv`) includes a fresh lexical index build.

## 2. When do embeddings and Jev help?

Retrieval uses metadata and at most three bodies with a 65,536-byte budget. Hit@3 counts queries where the delivered bodies contain a labeled passage. Jev judges the first excerpt for sufficiency. Routing was disabled to isolate evidence selection. Auto stops at a cosine gap of at least 0.04. Gated skips the judge for clear first hits. Comparison questions retain multiple sources.

| XL policy | Hit@1 | Delivered Hit@3 | Body tokens | Jev requests | Median ms | p95 ms | Max ms |
|---|---:|---:|---:|---:|---:|---:|---:|
| bm25_all | 65 | 83 | 78,071 | 0 | 145.492 | 350.845 | 18700.14 |
| bm25_jev | 65 | 79 | 60,461 | 213 | 334.374 | 686.225 | 19742.134 |
| remote_all | 104 | 138 | 111,560 | 0 | 136.052 | 354.761 | 18048.038 |
| remote_auto | 104 | 135 | 89,175 | 0 | 162.081 | 370.954 | 18822.984 |
| remote_jev | 104 | 120 | 64,800 | 213 | 342.238 | 646.764 | 23854.145 |
| remote_gated | 104 | 119 | 60,013 | 160 | 320.726 | 647.647 | 19111.315 |
| replay | 104 | 119 | 60,013 | 0 | 164.57 | 367.8 | 599.724 |
| live_jev | 103 | 118 | 63,529 | 213 | 438.446 | 18705.613 | 33429.032 |
| live_stable | 103 | 118 | 64,352 | 213 | 424.652 | 646.987 | 18999.441 |

Remote arms rerank up to 32 BM25 candidates with EmbeddingGemma 2. Query and document embeddings are precomputed except for `live_jev` and `live_stable`, which embed each query through the gateway. The latter uses `--stable-index` on immutable XL. The runs occurred at different times under different contention. The top document changed on one question between cached and live embeddings. Replay reuses stored gated verdicts. Times include pipe communication and occasional catalog checks. They exclude inter-request throttling, offline preparation and downstream generation. Token counts here cover Markdown bodies only. Detailed results (`scale/scale-summary.csv`) include JSON totals, misses and fallbacks. Paired tests (`scale/hit3-pairs.csv`) are exploratory with no multiplicity correction.

### User-visible cost of short answers

We reused the [KorQuAD fixture](QA.md) of 964 passages, one development question per article and 140 questions per condition. omp ran DeepSeek V4.1 Flash Eco with tools disabled on previously retrieved passages. The BM25 and BM25 + Jev baselines reuse saved retrieval from the preceding run. Each answer was generated once per condition with the same prompt. EM ignores whitespace, punctuation and case. F1 compares normalized characters.

| Policy | Gold sent | EM / 140 | F1 | Generation tokens | Lookup s | Generation s |
|---|---:|---:|---:|---:|---:|---:|
| bm25 | 115 | 91 | 0.7671 | 257,338 | 0.09 | 554.592 |
| bm25_first | 96 | 80 | 0.6718 | 138,402 | 0.179 | 455.018 |
| staged_auto | 122 | 97 | 0.7979 | 175,471 | 61.66 | 367.558 |
| bm25_jev | 111 | 89 | 0.7425 | 196,570 | 27.702 | 624.267 |
| remote_all | 122 | 96 | 0.8105 | 242,939 | 0.873 | 387.3 |
| remote_auto | 122 | 98 | 0.8074 | 181,883 | 0.818 | 394.098 |
| remote_jev | 117 | 93 | 0.7977 | 162,338 | 29.445 | 350.914 |
| remote_gated | 117 | 94 | 0.7841 | 168,987 | 14.339 | 473.032 |

Generation usage (`scale/answer-summary.csv`) sums input, cache and output tokens. Embedding and judge tokens are excluded. Lookup and generation were timed separately. Shared load, retries and provider caches affect these totals. Remote auto gained 12 exact matches and lost 5 versus BM25 (two-sided exact McNemar p = 0.143). Its one-answer lead over local staged auto is inconclusive. Gating reduced judge requests from 140 to 65, with 117 gold passages delivered in both conditions.

### First use and long sessions

- In four cold local queries over 10,215 pages, staged encoded nine inputs instead of 33. Median time fell from 34.67 to 11.06 s. This small sample includes inference and model startup.
- In three alternating trials (`scale/index-ab.csv`) on 100,000 pages, median initial indexing fell from 85.25 to 59.54 s. Adding one page went from 1.25 to 1.42 s. The optimization targets the initial build.
- On a private copy of XL we forced three catalog expirations. Median time on those requests was 24.13 s with periodic checks and 0.26 s with `--stable-index`. All 213 responses were byte-identical. This stress test isolates expiry cost. Only enable the flag on immutable data.

### Multi-source questions

On 120 MuSiQue questions (40 each with two, three and four hops), we inferred links from title mentions and capped the output at five sources.

| Link depth | Policy | All supports / 120 | JSON tokens | Median ms |
|---:|---|---:|---:|---:|
| 0 | BM25 | 6 | 83,774 | 3.524 |
| 1 | BM25 | 17 | 91,583 | 3.777 |
| 2 | BM25 | 15 | 97,464 | 3.888 |
| 1 | BM25 + gated Jev | 17 | 91,583 | 201.697 |

At depth one the judge added latency without improving support coverage. This test measures evidence retrieval only.

## Repeat the comparison

Use a release build, Python 3.11+, the Python tokenizers package and a local Qwen tokenizer JSON. Supply the Korean MIRACL corpus shards docs-0.jsonl.gz through docs-2.jsonl.gz and the development topics and qrels. The fixture builder reads all three shards even for XS. Allocate a fresh directory per run. Start small.

```sh
cargo build --release --locked
python bench/miracl_fixture.py "$CORPUS" "$TOPICS" "$QRELS" target/miracl --sizes 1000
python bench/levels.py target/release/okctx target/miracl/1000/wiki target/miracl/topics.tsv "$TOKENIZER" target/xs
python bench/paired_scale.py target/miracl/1000/wiki target/miracl "$TOKENIZER" target/xs --arms bm25_all bm25_first
```

The other supported sizes are 10000, 100000, 500000 and 1486752. For public data with configured embedding and Jev credentials, pass `--allow-network --arms remote_all remote_auto remote_jev remote_gated` to paired_scale.py. The first run populates vectors and may incur charges. Add `--stable-index` only for immutable fixtures. Use a new output directory with a copy of the warmed cache for cached comparisons. The live-query and forced-expiry diagnostics used separate cache copies and are outside this basic replay. Use [qa_links.py](qa_links.py) with `--depth 1` for multi-source checks. With the updated gate, link expansion keeps all selected sources and skips the evidence call. See [qa_answer.py](qa_answer.py) for opt-in answer generation.
