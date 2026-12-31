# Search cost and evidence quality

[English overview](../README.md#evaluation) · [한국어 요약](../README.ko.md#평가) · [First study](SCALE.md)

CSV paths shown as `code` are relative to `bench/` in the [benchmark data ZIP](https://github.com/BAEM1N/okctx/releases/download/v0.4.0/okctx-benchmarks-20261230.zip).

We tested two questions. How little work can the Rust CLI do while returning the same search results? When a model changes what an agent reads, does it also change the final answer?

## 1. Returning the same results faster

![Search time and JSON token totals on five Korean MIRACL collections](followup/scale.svg)

The latency columns compare two Linux release builds of okctx on the same immutable SQLite index. Both return up to three full bodies, with routing and embeddings off. The reading columns compare two ways to open results in the [separate reading-depth experiment](SCALE.md#1-how-much-does-the-agent-read).

| Passages | Previous p50 → updated p50 (ms) | Previous p95 → updated p95 (ms) | Faster pairs / 639 | Three bodies → titles then one (JSON tokens) |
|---:|---:|---:|---:|---:|
| 1,000 | 1.180 → 1.045 | 1.50 → 1.39 | 588 | 134,823 → 64,490 |
| 10,000 | 1.93 → 1.53 | 4.14 → 3.94 | 596 | 119,996 → 61,717 |
| 100,000 | 6.56 → 4.97 | 19.82 → 17.25 | 463 | 109,389 → 58,419 |
| 500,000 | 29.14 → 11.74 | 89.93 → 57.07 | 614 | 105,168 → 57,030 |
| 1,486,752 | 132.18 → 32.30 | 329.53 → 133.97 | 636 | 91,978 → 51,960 |

- We repeated the same 213 Korean MIRACL development queries three times in seeded order. Each pair alternated which build ran first. Each round started two fresh processes and excluded their first warmup. Both sides used `--stream --stable-index --explain`. The timer spans the request write and response read. The corresponding output bytes matched in all 3,195 pairs. Repeated queries measure timing variation. There are 213 distinct questions.
- The stream now retains a document length table per active bundle revision, resets scores only for visited documents and caches the frequencies of up to 256 broad terms. For a single bundle with at least 50,000 documents and a limit of at most eight, the scorer can defer broad postings and rescore possible winners in the original term order. It scans the full postings when the bound is loose. This shortcut ran on 303 of 639 XL queries.
- With **32 titles** in a single additional round per size, all 1,065 pairs also matched. XL median latency fell from 162.79 to 52.48 ms. S median latency increased from 2.48 to 2.55 ms. S and M p95 rose from 4.73 to 5.67 ms and from 22.74 to 27.82 ms. Timing and peak RSS (`followup/lexical.csv`) include per-process memory peaks that may reflect catalog checks during warmup.
- Progressive reading always opens the first title in this simulation. The token savings can cost evidence. At XL, BM25 delivers a labeled passage for 65 questions at rank one and 83 with three bodies. Going directly to the first body uses the fewest tokens when the agent already knows it needs exactly one.

## 2. Measuring startup and repeated work

We made a private copy of a lexical index, emptied the vector tables, alternated process order and used two CPU threads. Each staged call encodes the question and eight candidates, each cascade call the question and 32 candidates. Times include process startup. The operating system file cache may be warm. The peak column is the median of the maximum resident memory of each process.

| Isolated change | Pairs | Median time (s) | Median peak (MiB) | Same response |
|---|---:|---:|---:|---:|
| Gemma, staged batching | 12 | 7.42 → 5.65 | 643 → 685 | 12 |
| Gemma, cascade batching | 4 | 21.81 → 15.53 | 707 → 727 | 4 |
| Gemma, typed tokenizer loading after batching | 8 | 6.11 → 4.98 | 676 → 512 | 8 |
| Gemma, both changes together | 12 | 8.10 → 4.93 | 649 → 522 | 12 |
| Qwen, tokenizer loading | 6 | 11.07 → 11.47 | 979 → 990 | 6 |

Each row uses an independent pair of runs. The two Gemma changes together cut median first-query time by 39% in this sample. Tokenizer and session initialization dropped from 1.97 to 0.94 s. The tokenizer uses the same library with a typed BPE reader and a generic fallback. Across 3,815 strings per model with and without special tokens, all 15,260 encodings agreed on token IDs, attention masks, special-token masks and offsets.

Gemma batches up to four similar-length inputs, caps padded work at 512 tokens per group and falls back to single inputs for incompatible graphs. The smallest cosine similarity to the serial vectors was 0.999999 in the combined trials. Floating-point values changed. The response bytes stayed identical. Qwen still processes one input at a time. A separate exploratory ONNX test with 32 descriptions and right padding saw a minimum cosine of 0.855 for batches of four with little time saved. Startup data (`followup/startup.csv`) · Qwen batch probe (`followup/qwen-batch.csv`)

On the 460-question local stream (`followup/local-stream.csv`), both processes started with empty vectors. Alternating calls yielded identical JSON on all questions. Batching reduced total time from 741.75 s to 590.31 s and p95 from 4.67 to 3.23 s. Median time was essentially flat, 1.064 versus 1.066 s. Peak RSS grew from 778 to 830 MiB. This test isolates batching before the tokenizer change. The first 100 queries accounted for 101.19 s of the 151.44 s saved.

For **exact output budgets**, reusing the Qwen tokenizer in a stream reduced median time on the 139 subsequent requests from 458.33 to 11.05 ms. The first request took about 528 ms in both versions in this earlier test. All 140 JSON responses matched and stayed within 512 tokens. On 459 subsequent requests with precomputed remote vectors and a byte budget, median time fell from 5.21 to 3.10 ms. Budget and cache timings (`followup/budget.csv`)

### Can a decision change the output?

With no tokenizer, the entire JSON line is charged by UTF-8 byte. Before sending an excerpt, the CLI checks whether the smallest possible next row can fit after the protected evidence. A negative check avoids the judge entirely. Exact-token budgets bypass this byte shortcut.

| Budget | Verdict lookups before → after | Oversized first rows | Delivered Hit@3 / 460 |
|---|---:|---:|---:|
| 500 bytes | 104 → 0 | 460 | 0 |
| 1,024 bytes | 104 → 23 | 322 | 101 |
| 2,048 bytes | 104 → 68 | 23 | 322 |
| 4,096 bytes | 104 → 103 | 1 | 384 |
| 65,536 bytes | 104 → 104 | 0 | 394 |
| 512 Qwen tokens | 104 → 104 | 63 | 291 |

We replayed the same real cached Jev verdicts with the same Gemma vectors. All 2,760 output pairs matched byte for byte. These counts measure avoided verdict lookups (`followup/gate-budget.csv`). A cache miss would require a network request. Use the 500-byte default for titles and short sections. For a full-body request, a row containing an ID and `null` requires another read before citation. The measurements above stop at the first response.

## 3. When does a decision model help?

Automatic stopping cuts the list at the first adjacent cosine gap of at least 0.04. The new `cautious` policy protects near ties. The new `gated` policy starts with exactly the same local choice and may shorten it using a positive Jev verdict with confidence of at least 0.95. The query router was off. [Policy details](../docs/Decision.md#limit-evidence-with-a-conditional-judge)

The earlier policy, `gated_v1`, often stopped after a single passage. The new policy uses at most one judge call per query and never lets Jev remove the runner-up when the first gap is below 0.04. The prior 140 KorQuAD questions and MIRACL development labels informed these heuristics. Treat MIRACL as calibration evidence.

| XL, 213 queries | Delivered Hit@3 | Body tokens | Successful judgments |
|---|---:|---:|---:|
| BM25, up to three | 83 | 78,071 | 0 |
| Gemma, up to three | 138 | 111,560 | 0 |
| Gemma, auto | 135 | 89,175 | 0 |
| Gemma, cautious | 138 | 97,044 | 0 |
| Gemma, gated v1 | 119 | 60,013 | 160 |
| Gemma, gated v2 | 135 | 90,209 | 44 |

Remote reranking uses the 32 leading BM25 candidates and EmbeddingGemma 2 by default. With cached vectors, v2 delivered a labeled passage on 16 more questions than v1, used 116 fewer judgments and returned 30,196 more body tokens. Its coverage matched auto, which used 1,034 fewer tokens. Replaying cached verdicts reproduced the same ordered passages across all five sizes. All 35 conditions (`followup/scale.csv`)

### Isolating the effect of Jev

Holding the local score rule and ordered embedding results fixed gives the following differences between cautious and gated. Saved tokens refer to Markdown bodies counted with the Qwen tokenizer, before any generation. Lost support counts questions where truncation removed every labeled result.

| Dataset | Successful judgments | Shorter replies | Lost support | Body tokens saved |
|---|---:|---:|---:|---:|
| KorQuAD · Gemma, 32 candidates | 104 | 68 | 0 | 10.9% |
| KorQuAD · local Gemma, 8 candidates | 116 | 72 | 0 | 11.9% |
| KorQuAD · Qwen, 32 candidates | 79 | 29 | 1 | 4.9% |
| MIRACL XS | 18 | 8 | 0 | 2.3% |
| MIRACL S | 27 | 14 | 0 | 3.9% |
| MIRACL M | 35 | 28 | 1 | 8.2% |
| MIRACL L | 52 | 30 | 2 | 8.3% |
| MIRACL XL | 44 | 29 | 3 | 7.0% |

One additional Qwen judgment failed and kept the local fallback. We retained the failure in the comparison. The policy has no universal advantage. Check evidence coverage on the intended corpus before enabling the external step. Matched comparisons (`followup/marginal.csv`)

### Real-time query embedding

For every request we removed the question vector from an isolated cache, kept document vectors, verified exactly one embedding miss and required a fresh Jev call when the gate opened. Order alternated within each pair. Both CLI processes received a warmup on an unrelated empty lookup. The top ranked document agreed across policies on all paired questions.

| Collection | Policy | Delivered Hit@3 | Body tokens | Jev calls | p50 / p95 (ms) |
|---|---|---:|---:|---:|---:|
| KorQuAD, 115 questions | auto | 99 | 80,454 | 0 | 98.02 / 123.21 |
| KorQuAD, 115 questions | gated | 100 | 81,701 | 22 | 98.79 / 304.53 |
| MIRACL XL, 213 questions | auto | 135 | 89,189 | 0 | 168.51 / 387.97 |
| MIRACL XL, 213 questions | gated | 135 | 90,268 | 43 | 204.29 / 449.26 |

The KorQuAD subset takes the first shuffled question per article from the new sample. Timings include successful network calls and exclude rate limiting, failed attempts and retry waits. One XL gated request needed three retries. One KorQuAD auto lookup took 4.50 seconds. Live query data (`followup/fresh.csv`)

## 4. Did the final answer improve?

We selected 460 additional questions from KorQuAD v1.0 development with seed 20261228. None repeat the original 140 question IDs, normalized question strings or gold paragraphs. They cover 343 gold paragraphs across 115 articles, four questions per article. Articles can overlap with the first study. This tests new questions and paragraphs within a familiar corpus of 964 passages.

The generator was omp with DeepSeek V4.1 Flash Eco at the xhigh setting. It received only the question and ordered bodies. Tools, extra context files, sessions and extensions were disabled. Exact match normalizes case, punctuation, Unicode NFC and whitespace. Character F1 measures character overlap. Each answer is scored against the best reference. This metric is separate from the official KorQuAD leaderboard.

| Method | Hit@1 | Sent Hit@3 | Exact / 460 | Char F1 | Generation tokens | Lookup s | Generation s |
|---|---:|---:|---:|---:|---:|---:|---:|
| BM25 · 3 | 304 | 370 | 306 | 0.7778 | 806,963 | 1.1 | 1,358.8 |
| BM25 · first | 304 | 304 | 271 | 0.6805 | 451,575 | 0.5 | 1,475.0 |
| Local Gemma · 3 | 330 | 395 | 322 | 0.8082 | 817,872 | 176.8 | 1,475.1 |
| Local Gemma · auto | 330 | 383 | 325 | 0.8051 | 589,579 | 184.3 | 1,484.1 |
| Local Gemma · cautious | 330 | 389 | 328 | 0.8124 | 641,237 | 175.4 | 1,493.7 |
| Local Gemma · gated | 330 | 389 | 327 | 0.8118 | 599,030 | 204.9 | 1,493.1 |
| Gemma · 3 | 329 | 400 | 331 | 0.8361 | 834,598 | 3.6 | 1,745.5 |
| Gemma · auto | 329 | 391 | 334 | 0.8272 | 629,652 | 2.9 | 1,666.0 |
| Gemma · cautious | 329 | 394 | 335 | 0.8330 | 672,213 | 2.0 | 1,722.6 |
| Gemma · Jev | 329 | 392 | 331 | 0.8381 | 585,613 | 94.7 | 1,655.8 |
| Gemma · gated v1 | 329 | 387 | 330 | 0.8271 | 563,360 | 48.3 | 1,639.4 |
| Gemma · gated v2 | 329 | 394 | 335 | 0.8332 | 632,014 | 24.2 | 1,660.8 |
| Qwen · 3 | 312 | 395 | 333 | 0.8308 | 807,541 | 4.2 | 1,511.3 |
| Qwen · auto | 312 | 362 | 312 | 0.7781 | 556,082 | 2.6 | 1,437.2 |
| Qwen · cautious | 312 | 376 | 321 | 0.7972 | 579,643 | 2.1 | 1,376.0 |
| Qwen · gated | 312 | 375 | 320 | 0.7975 | 564,144 | 18.9 | 1,346.3 |

Gemma auto delivered 28 more exact answers than BM25 with 22.0% fewer generation tokens. Summed generation time was 22.6% longer under shared service load. In an offline-first setup, local staged auto delivered 19 more exact answers with 26.9% fewer generation tokens and substantially more retrieval time. Adding the updated judge to Gemma auto changed the stopping rule as well. It gained just one exact answer, added 2,362 generation tokens and increased lookup time from 2.92 to 24.16 s. Use cautious as the control to isolate the judgment step.

- **Local Gemma · auto versus BM25 · 3** gained 37 exact matches and lost 18. The net change was +4.13 pp (95% interval +0.87 to +7.39). Generation usage changed by -217,384 tokens.
- **Gemma · auto versus BM25 · 3** gained 47 exact matches and lost 19. The net change was +6.09 pp (95% interval +2.61 to +9.57). Generation usage changed by -177,311 tokens.
- **Gemma · 3 versus Qwen · 3** gained 21 exact matches and lost 23. The net change was -0.43 pp (95% interval -3.26 to +2.17). Generation usage changed by +27,057 tokens.
- **Gemma · auto versus Qwen · auto** gained 35 exact matches and lost 13. The net change was +4.78 pp (95% interval +1.96 to +7.61). Generation usage changed by +73,570 tokens.
- **Gemma · gated v2 versus Gemma · gated v1** gained 8 exact matches and lost 3. The net change was +1.09 pp (95% interval -0.22 to +2.61). Generation usage changed by +68,654 tokens.
- **Gemma · gated v2 versus Gemma · auto** gained 1 exact match and lost 0. The net change was +0.22 pp (95% interval +0.00 to +0.65). Generation usage changed by +2,362 tokens.
- **Gemma · gated v2 versus Gemma · cautious** gained 1 exact match and lost 1. The net change was +0.00 pp (95% interval -0.65 to +0.65). Generation usage changed by -40,199 tokens.
- **Local Gemma · gated versus Local Gemma · cautious** gained 1 exact match and lost 2. The net change was -0.22 pp (95% interval -1.09 to +0.43). Generation usage changed by -42,207 tokens.
- **Qwen · gated versus Qwen · cautious** gained 1 exact match and lost 2. The net change was -0.22 pp (95% interval -1.09 to +0.43). Generation usage changed by -15,499 tokens.

There were 7,360 method–question pairs and 2,162 distinct requests. We reused an answer only for the same model, question record and byte-equivalent ordered bodies. The first ten conditions used 1,974 unique responses. Six additional conditions needed 188 new ones. The question and passages were sent to the model. The references were used only for scoring.

The two generation batches spanned **49 min 49 s** with up to three concurrent workers. We measured from creation of the first response log at 09:40:52.777 UTC to the final write of the combined log at 10:30:42.085 UTC on 2026-12-28. This interval includes the 11.67 s gap between the two batches. It excludes retrieval, prompt preparation before the first log, and final scoring. It is a shared queue duration across methods.

The 2,162 distinct responses used **3,345,027 tokens** in total, with 2,388,352 input, 555,008 cache read, 0 cache write and 401,667 output tokens. Do not add the per-method totals for billing.

- The local staged methods rank eight candidates with the installed CPU model. The remote methods rank 32 using the named service. Both shortlist width and model execution differ. Timing includes lookup but excludes the offline preparation of remote vectors. The staged lookup uses cached document vectors. The primary answer-generation comparisons use the same 65,536-byte limit.
- The `generation_s` column sums per-request omp elapsed times. Each method reuses the timing and usage of shared inputs. Requests overlapped with up to three workers, so totals differ from elapsed wall time. Provider caches, retries and network contention affect time. We timed retrieval separately. These are fixed-evidence answers with no agent-selected tool loop.
- Generation usage adds input, cache reads, cache writes and output per successful reply. Embedding and decision usage is outside that counter. Body tokens use the Qwen tokenizer and never enter that sum directly.
- The paired intervals resample 115 articles with replacement, keeping the four questions together, over 10,000 draws with seed 20261228. Percentile intervals are exploratory, with no multiplicity correction. They measure question-sample variation and omit repeat-generation variance.

All answer results (`followup/answers.csv`) · Retrieval costs (`followup/qa-retrieval.csv`) · Unique response totals (`followup/calls.csv`) · Paired intervals (`followup/contrasts.csv`)

## 5. Multiple sources

We held back the first 120 MuSiQue questions for development. Eight further cohorts of 120 questions each used 40 questions per hop count from two through four. Each cohort has a separate pooled corpus, with possible passage overlap across cohorts. We inferred links from mentions of titles without using support labels, followed breadth-first links and capped the combined result at five documents.

| Starting documents | Depth | All supports / 960 | JSON tokens | Median ms |
|---|---:|---:|---:|---:|
| Ranked list only | 0 | 66 | 702,757 | 3.47 |
| First | 1 | 132 | 767,489 | 3.75 |
| First | 2 | 126 | 805,717 | 3.92 |
| First two | 1 | 134 | 802,671 | 3.89 |

One link hop doubled the number of questions with all supports, though this still covered only 13.8% of questions. Reserving a second ranked document gained two more at a cost of 35,182 tokens. The default remains one starting document. `--link-seeds 2` or `3` is available for questions spanning separate sources. These are retrieval measurements (`followup/links.csv`) with no generated answers.

## Reproduction

Use Linux x86-64 for the timing scripts. The runs used Rust 1.94.1, Python 3.11 and the locked release build. Five concurrent workers on one node shared storage, each capped at two CPUs and 4 GiB. A separate process ran the generation queue. The first and later builds were development snapshots. The version string alone does not identify the earlier executable. Supply two saved builds for a fresh paired run. The initial `gated_v1` is archived experimental behavior and has no current CLI flag.

### Prepare public data

See [QA input hashes](QA.md#reproduce) and [MIRACL data layout](SCALE.md#repeat-the-comparison). Keep the labels outside the wiki. Set `TOKENIZER` to the Qwen tokenizer JSON and place the ONNX runtime beside each tested binary for local embeddings. Use a fresh output directory at every step. On immutable data, `--stable-index` skips periodic filesystem checks after a normal first lookup.

```sh
cargo build --release --locked
python -m pip install tokenizers==0.22.2
exe=target/release/okctx
python bench/qa_fixture.py target/korquad.json target/original
python bench/qa_split.py target/korquad.json target/original/questions.json target/held/questions.json
cp -R target/original/wiki target/held/wiki
python bench/paired_scale.py target/held/wiki target/held/questions.json "$TOKENIZER" target/local --exe "$exe" --stable-index --arms bm25_all bm25_first
python bench/paired_scale.py target/held/wiki target/held/questions.json "$TOKENIZER" target/cpu --exe "$exe" --stable-index --arms staged_all staged_auto staged_cautious
python bench/paired_startup.py "$BEFORE" "$exe" target/held/wiki target/held/questions.json target/local/cache target/cold.csv --model gemma
python bench/paired_local.py "$BEFORE" "$exe" target/held/wiki target/held/questions.json target/local/cache target/streams
```

For the lexical stream comparison, create a MIRACL fixture and index with [the first study's commands](SCALE.md#repeat-the-comparison) and run the following. For the 32-title check use a fresh output folder, `--limit 32 --rounds 1`. Keep sufficient disk space for an isolated SQLite backup.

```sh
python bench/paired_stream.py "$BEFORE" "$exe" target/miracl/1000/wiki target/miracl/topics.tsv target/xs/cache target/pairs --rounds 3 --limit 3 --explain
for cohort in 1 2 3 4 5 6 7 8
do
  python bench/qa_links.py target/musique_ans_v1.0_dev.jsonl "$exe" "$TOKENIZER" "target/base-$cohort.csv" --cohort "$cohort"
  python bench/qa_links.py target/musique_ans_v1.0_dev.jsonl "$exe" "$TOKENIZER" "target/pair-$cohort.csv" --cohort "$cohort" --depth 1 --link-seeds 2
done
```

### Opt-in network runs

Only use shareable passages. The following commands require configured embeddings and judge credentials. Remote calls may incur fees. A first run populates missing vectors, so its latency includes preparation. To measure cached vectors, first run `remote_all` on its own, then copy the closed cache to a new directory before running the remaining methods. For Qwen set `OKCTX_EMBEDDING_MODEL=qwen3-embedding-0.6b`. Use `--budget 500` or `--budget 512 --exact-budget` to examine oversized rows with the same retrieval script.

```sh
python bench/paired_scale.py target/held/wiki target/held/questions.json "$TOKENIZER" target/gemma --exe "$exe" --stable-index --allow-network --arms remote_all remote_auto remote_cautious remote_gated remote_jev
python bench/paired_scale.py target/held/wiki target/held/questions.json "$TOKENIZER" target/local-judge --exe "$exe" --stable-index --allow-network --arms staged_gated
```

These commands prepare an example three-way generation comparison. The first command is a request-count preview. Append `--live` only after reviewing the model settings and cost. Use `NAME=CSV` once per arm, `--workers 3` for the measured concurrency, and `--reuse` with a previous completed output folder for a superset of the same inputs. The scoring script reads the completed pairing and unique-response CSVs offline. It rejects missing pairs, corrupt token totals and inconsistent articles.

```sh
python bench/paired_answers.py target/held target/scores --model "$OMP_MODEL" --workers 3 bm25_all=target/local/results/bm25_all.csv gemma_cautious=target/gemma/results/remote_cautious.csv gated_v2=target/gemma/results/remote_gated.csv
# After the explicitly enabled generation run
python bench/paired_report.py target/scores target/report
python bench/test_paired.py
python bench/followup_chart.py
```
