# How much context does an agent need?

[한국어](README.ko.md) · [Run the experiments](REPRODUCE.md) · [Metric definitions](../docs/Benchmarks.md) · [CSV files](https://github.com/BAEM1N/okctx/releases/download/v0.4.0/okctx-benchmarks-20261230.zip) · [Project](../README.md)

Measurements from 29–30 December 2026. Three decisions matter in practice. Does the agent know the right file? Does it need one fact or several sources? Will the next query reuse a model, a vector, or neither?

| If you need… | Start with | What to check |
|---|---|---|
| One known document | `context project:file.md` and `--section N` | A required full read can cost more if split into many pages. |
| A quick lookup by name | BM25, list titles, open an ID | Search terms need to appear in the indexed metadata. |
| A paraphrase | A local semantic search, or rerank a short list using `--mode staged` | Reranking cannot recover a source absent from the lexical shortlist. |
| Several pieces of evidence | `--evidence all --follow-links 1 --link-seeds 2 --link-limit 2` | Count questions with **all** supporting sources. |
| Less transmitted text | Compare `auto`, `cautious` and opt-in `gated` | Include the judge’s own latency and cost. |

## What happens when every question runs end to end?

We ran 460 KorQuAD questions under three search policies, from a fresh query embedding to a newly generated answer. Each question used all three policies. We cycled through six permutations of the policies and generated **1,380 separate answers**, even when two inputs matched. The document vectors were ready. The agent used omp, DeepSeek V4.1 Flash Eco at xhigh and no tools. One oversized passage needed three extra reads under each policy.

| Policy | Jev calls | Hit@3 | Exact matches | Generation tokens¹ | Search, s | Total, s | p50 / p95, s |
|---|---:|---:|---:|---:|---:|---:|---:|
| Auto | 0 | 382 | 318 | 580,827 | 45.66 | 2,639.41 | 1.98 / 21.13 |
| Gated | 93 | 385 | 323 | 581,882 | 66.33 | 2,617.93 | 2.02 / 29.28 |
| Gated, 2 KiB minimum | 25 | 385 | 315 | 584,328 | 50.94 | 2,482.75 | 2.04 / 20.63 |

¹ Tokens include input, cache reads and output for the answer model. Search includes follow-up reads. Total is the sum of per-question elapsed times, excluding the pause between requests. We kept all 28 requests that took over a minute. The three conditions each ranked the right passage first 329 times.

**Start with auto.** Gated gained 5 exact matches, or 1.09 percentage points. The paired 95% interval runs from −1.30 to +3.70 points across 10,000 resamples of 115 articles. Of the 31 questions that changed input, each method won once. All five net wins came from identical inputs. The observed difference cannot establish that the judge improved the answers.

**Use a minimum to reduce judge traffic.** A 2,048-byte savings threshold cut 68 of 93 decisions. The estimate for elapsed time versus gated was −0.29 seconds per question, with a 95% interval from −2.03 to +1.39 seconds. The answer model consumed 2,446 more tokens. Test thresholds on your own workload.

End-to-end measurements(`results/pipeline.csv`) · Paired intervals(`results/pipeline-contrasts.csv`) · [Protocol and restart](REPRODUCE.md#7-independent-answers-for-every-policy--조건마다-새로-답변-생성)

## Choosing a search method

Should a model decide which search to run? We compared the same 460 KorQuAD questions on a 964-page catalog. Document vectors were ready. Each condition started without query vectors. We used CPU Gemma, a three-result limit, automatic reading, a 4,096-byte response budget, and counted any follow-up by ID. The five live conditions rotated order. The last row replayed stored Jev decisions later, without credentials.

| Method | Hit@1 | Hit@3 | Exact | JSON tokens | Generation tokens¹ | Lookup s | Generation s | Est. USD |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| BM25 | 304 | 362 | 302 | 464,417 | 732,080 | 0.70 | 1,557.32 | 0.02643 |
| Adaptive | 330 | 379 | 329 | 327,525 | 598,829 | 190.20 | 1,595.80 | 0.02216 |
| Semantic | 330 | 379 | 329 | 323,043 | 594,674 | 217.31 | 1,596.64 | 0.02203 |
| Hybrid | 344 | 400 | 333 | 472,199 | 738,441 | 200.36 | 1,463.95 | 0.02651 |
| Live Jev | 339 | 397 | 332 | 463,913 | 730,388 | 291.13 | 1,459.63 | 0.03749 |
| Cached route | 339 | 397 | 332 | 463,913 | 730,388 | 186.65 | 1,459.63 | 0.02626 |

¹ Generation counts include the answer model's input, cached tokens and output. JSON is a separate view of retrieval traffic. Do not add it to generation. Cost includes live routing when used and excludes CPU time. The cached row assumes existing decisions. It excludes the cost of filling that cache.

**Fixed hybrid found the most gold passages.** At 0.75, 427 of 460 Jev recommendations met the threshold. After fallback, 425 questions used hybrid and 35 used semantic. Compared with always using hybrid, the router found one extra gold passage and lost four. Median lookup went from 427.88 to 623.41 ms. Reading the same decisions from cache took 399.96 ms, with all response bytes matching live retrieval. Query vectors were rebuilt for that replay.

**The answer changed little.** Against hybrid, the router used the same ordered passages on 430 questions. It won two exact matches and lost three. The difference was −0.22 percentage points, with a 95% interval of −1.09 to +0.65 from 10,000 paired resamples of 115 source articles. It saved 17.5 answer-model tokens per question on average, before routing. Against adaptive it won 18 and lost 15, at a cost of 286 additional answer-model tokens per question. Sweeping thresholds from 0.50 to 1.00 on saved decisions gave 331–334 exact matches. This exploratory replay does not establish a new default.

**What we actually ran.** Across 2,760 condition-question pairs, 1,219 distinct prompts were sufficient. We reused 979 verified responses and generated 240 new ones through omp and DeepSeek V4.1 Flash Eco. New generation cost $0.015961482. The 460 routing calls added $0.011225214. Incremental total was **$0.027186696**. Timing and cost columns above estimate running each method on its own, so summing rows would count the same generation multiple times. For independent generation per condition, see the preceding study.

Retrieval (`results/routes.csv`) · Paired changes (`results/route-contrasts.csv`) · Per query (`results/route-observations.csv`) · Answers (`results/route-answers.csv`) · Answer contrasts (`results/route-answer-contrasts.csv`) · Calls (`results/route-calls.csv`) · Thresholds (`results/route-thresholds.csv`) · [Reproduce](REPRODUCE.md)

### Can the local encoder run while Jev decides?

For a routed stream with one warm local encoder, `--overlap-routing` starts a new query embedding during the HTTP request. We ran two live streams on the same 460 questions and alternated which ran first. **Median lookup fell 35.0%**, with a separate judgment in each arm. The first request used the ordinary cold path in both. The measurements include follow-up reads and exclude the rate limiter.

| Execution | First ms | p50 ms | p95 ms | Total s | Hit@3 | Exact¹ | JSON tokens | Answer tokens¹ |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Serial | 1,792 | 638.16 | 724.17 | 298.02 | 397 | 332 | 463,459 | 729,975 |
| Overlap | 1,687 | 414.49 | 459.86 | 193.26 | 397 | 332 | 464,003 | 729,944 |

¹ For each of the 920 lookups we verified the response against its fixed search method. The answer, including its token count, was reused only for identical evidence from the earlier controlled run. There were no new answer calls. The two streams together cost **$0.022450428** in routing. This option changes when work runs. It still placed one decision call per question.

- The paired saving averaged 227.74 ms per question. A 95% interval from 10,000 article-level resamples was 224.12–231.44 ms. This measures variation across this question sample. It does not include day-to-day variation in network or machine load.
- The independently sampled live decisions produced the same route and bytes on 457 pairs. We fed the recorded serial decisions to the overlapping stream through a local fixture. All 460 responses then matched. This second run checks correctness only.
- The overlapping stream consumed all 459 speculative encodes. Neither stream chose BM25 for any question. Peak RSS was 503,296 KiB serial and 504,288 KiB overlapping in one process per arm. On a BM25 route, speculative work can delay retrieval and its vector is discarded. The default is serial.

Summary (`results/overlap.csv`) · Paired estimates (`results/overlap-change.csv`) · All requests (`results/overlap-queries.csv`) · [Usage](../docs/Decision.md) · [Reproduce](REPRODUCE.md)

## Twelve retrieval settings with shared answers

How much does a retrieval choice affect the final answer? The following comparison fixes **460 KorQuAD v1.0 questions from 115 articles**, the 964-paragraph collection, a 4,096-byte first page and the answer prompt. We excluded the original 140 questions and any further questions whose gold paragraph appeared in that set. Document titles and descriptions remain searchable. Each policy can deliver at most three ranked passages. An oversized first result is counted after the agent reads its body by ID. All counts are out of 460.

| Method | Hit@1 | Hit@3 | EM | JSON tokens | Generation tokens | Lookup s | Generation s |
|---|---:|---:|---:|---:|---:|---:|---:|
| BM25 · 1 | 304 | 304 | 271 | 182,082 | 451,575 | 0.56 | 1,474.98 |
| BM25 · 3 | 304 | 362 | 302 | 464,609 | 732,080 | 0.68 | 1,557.32 |
| CPU Gemma · staged auto | 330 | 376 | 322 | 291,895 | 558,687 | 174.55 | 1,473.52 |
| Qwen · 3 | 312 | 385 | 323 | 471,763 | 744,681 | 2.02 | 1,506.41 |
| Qwen · auto | 312 | 355 | 304 | 275,901 | 534,024 | 1.96 | 1,406.13 |
| Gemma · 3 | 329 | 391 | 326 | 467,499 | 748,080 | 2.05 | 1,657.22 |
| Gemma · cautious | 329 | 385 | 332 | 343,588 | 623,465 | 1.98 | 1,672.69 |
| Memo Gemma · gated | 329 | 385 | 332 | 311,303 | 592,569 | 20.60 | 1,614.41 |
| Memo Gemma · minimum | 329 | 385 | 333 | 328,008 | 608,428 | 7.19 | 1,672.25 |
| Fresh Gemma · auto | 329 | 382 | 331 | 309,108 | 590,562 | 47.05 | 1,611.46 |
| Fresh Gemma · gated | 329 | 385 | 332 | 311,382 | 592,699 | 65.33 | 1,616.71 |
| Fresh Gemma · minimum | 329 | 385 | 333 | 328,400 | 608,777 | 50.51 | 1,671.52 |

**Reading the table.** Hit@1 and Hit@3 count questions whose labeled paragraph reached the generator. EM is normalized exact match. It can differ from retrieval success. JSON and generation are separate token counts. Times sum individual requests within each column. These runs do not measure concurrent throughput or complete agent sessions.

- **The fastest result depends on the task.** BM25 with one body took 0.56 s across the sample and produced 271 exact answers. The three-body setting produced 302. Local Gemma used up to eight BM25 candidates. It achieved 322 exact answers with 558,687 generation tokens and much more lookup time.
- **Fresh Gemma auto vs BM25 with up to three bodies.** The paired answer comparison gained 48 and lost 19. The difference is +6.30 percentage points (95% interval +2.83 to +9.78), with about 308 fewer generation tokens per question. The hosted ranker uses up to 32 lexical candidates. The retrieval policy and read depth both change here.
- **Isolate the judgment.** In the two fresh gated runs, the 2,048-byte minimum removed 68 of 93 calls. Total lookup fell by 14.8 s. Generation grew by 16,078 tokens. The sum of measured lookup and assigned generation time rose from 1,682 to 1,722 s. Only one additional answer matched. A generator repeat below shows why that difference is inconclusive.
- **A smaller payload can be a useful goal of its own.** Fresh gated and cached Gemma cautious each achieved 332 exact answers. Gated used 30,766 fewer generation tokens but required a judge. Their lookup times also reflect different query-cache states.

**Run conditions.** BM25 and the first five model rows come from a prior 4,096-byte run. CPU Gemma uses a local ONNX encoder. Hosted Qwen3-Embedding-0.6B and EmbeddingGemma-2 use prepared document vectors. “Memo” keeps hosted query vectors, with fresh judgment. “Fresh” recomputes every query vector. `minimum` applies `--judge-min-savings 2048` to `--evidence gated`. With no explicit minimum, the CLI still skips a judgment that cannot shrink the actual serialized page. In a separate cached replay, that check reduced requests from 103 to 92 without changing the ordered evidence.

**Answer accounting.** omp 19.8.15 and DeepSeek V4.1 Flash Eco at xhigh received the question and ordered bodies, with tools disabled. We evaluated 5,520 settings across 1,848 unique inputs. The same question, fixture, model and ordered bodies reuse one verified generation, including its observed usage and duration. The 12 rows are hypothetical totals if each method served every question. Their sum would double count many calls. We resampled 115 article groups 10,000 times for the paired intervals. These exploratory comparisons use a separate scoring convention from the official leaderboard.

Answer metrics, F1, p95 and estimated USD (`results/qa-methods.csv`) · Paired changes (`results/qa-contrasts.csv`) · [Older full-body comparison](FOLLOWUP.md#4-did-the-final-answer-improve)

### What changes when the generator runs again?

For cached query vectors, the two gated policies gave different inputs on 40 questions. We drew another 40 with identical inputs. Each group was regenerated in both conditions three times, alternating which condition ran first. This required **480 independent generations**. The identical-input controls give a sense of model variability.

| Input group | EM without minimum | EM with minimum | Pairs where correctness changed | Total generation tokens |
|---|---:|---:|---:|---:|
| Changed evidence | 103/120 | 105/120 | 2 | 120,593 → 168,035 |
| Same evidence | 74/120 | 77/120 | 9 | 148,321 → 148,474 |

The observed difference for changed evidence was +1.67 percentage points (article-cluster interval 0 to +4.17). Timing totals are sensitive to long responses. Median generation latency for that subset was 1.69 vs 1.61 seconds. The 120 pairs in a row repeat 40 questions and cannot establish an accuracy gain across the whole corpus.

Usage by condition (`results/answer-repeats.csv`) · Variability and intervals (`results/answer-variation.csv`)

### Fresh queries at two scales

The next table measures the **first response only**. We rotated the order of three policies for each question, removed each applicable query vector and cleared decision caches at the start. Exactly one vector was generated on every request. All 2,019 requests completed without a retry. Document vectors were already available. Waits for rate limits are outside the timer.

| Dataset and policy | Hit@1 | Hit@3 | Jev calls | JSON tokens | p50 ms | p95 ms | Total s |
|---|---:|---:|---:|---:|---:|---:|---:|
| KorQuAD · auto | 328 | 381 | 0 | 307,570 | 98.7 | 109.8 | 47.03 |
| KorQuAD · gated | 328 | 384 | 93 | 309,844 | 100.3 | 320.7 | 65.31 |
| KorQuAD · minimum | 328 | 384 | 25 | 326,862 | 99.5 | 277.1 | 50.49 |
| MIRACL XL · auto | 102 | 134 | 0 | 97,113 | 176.3 | 392.4 | 45.07 |
| MIRACL XL · gated | 102 | 134 | 43 | 98,311 | 208.8 | 488.9 | 53.25 |
| MIRACL XL · minimum | 102 | 137 | 1 | 105,043 | 173.6 | 390.3 | 44.40 |

XL is the 1,486,752-passage Korean MIRACL collection. The minimum reduced judge traffic to one request because the other pages had little room to shrink. Three more queries received a relevant passage. There is no generated-answer score for XL. Both datasets had one oversized first result per method. The earlier KorQuAD table includes the follow-up reads.

Misses, calls, p95 and failures (`results/fresh.csv`) · [Earlier corpus sizes and reading depth](SCALE.md) · [Five-scale latency measurements](FOLLOWUP.md#1-returning-the-same-results-faster)

### Costs in USD

For this gateway snapshot, generator prices per million tokens were $0.030 input, $0.0006 cache read and $0.12 output. No cache writes were charged in this sample. Estimated generation totals were **$0.09960** across 1,848 unique answers and **$0.01887** for the additional 480 repeats. The gateway recorded $0.00373 for 118 live decisions in the memo experiment. The fresh retrieval runs together added $0.00478 for 162 judgments and $0.000113 for 2,019 query embeddings. Document preparation, storage and CPU are excluded. These are run-specific observations. Use your own provider rates for planning.

Across the separate end-to-end run, the estimated cost of 1,380 generations was $0.062565. The gateway recorded $0.003727 for judgments and $0.000085 for query embeddings during that run, including the interrupted lookup. The combined estimate was $0.06638.

**Can fewer tokens cover the judge fee?** Use a local rule with the same score thresholds as the reference. Across two cached-query policies, 118 judgments saved an estimated $0.001378 of generation and cost $0.003731. The net increase was $0.002353. Break-even was about $0.00001168 per judgment at these generation prices. The reference repeats once per policy over the same 460 questions. This estimate reuses the answer matrix. Cost breakdown(`results/judge-value.csv`) · [Apply your own rates](REPRODUCE.md#8-when-does-a-judge-pay-for-itself--판단-비용까지-비교하기)

## How many candidate documents should reach the embedder?

**The default stays at 32.** Fifteen documents and a question fit in a single embedding batch. This kept coverage close to the reference on KorQuAD, yet cost 22 net hits across 213 Korean MIRACL questions. Validate a smaller budget on the target wiki.

| Dataset | Candidates | Hit@1 | Hit@3 | Gains / losses | JSON tokens | p50 ms | p95 ms |
|---|---:|---:|---:|---:|---:|---:|---:|
| KorQuAD | 3 | 327 | 355 | 9 / 35 | 266,214 | 1.53 | 2.00 |
| KorQuAD | 8 | 330 | 376 | 7 / 12 | 292,706 | 2.08 | 2.62 |
| KorQuAD | 15 | 327 | 383 | 7 / 5 | 304,484 | 2.81 | 3.40 |
| KorQuAD | 16 | 326 | 383 | 6 / 4 | 304,819 | 2.78 | 3.28 |
| KorQuAD | 31 | 328 | 381 | 0 / 0 | 307,412 | 4.24 | 4.75 |
| KorQuAD | 32 | 328 | 381 | 0 / 0 | 307,570 | 4.26 | 4.78 |
| MIRACL XL | 3 | 78 | 82 | 1 / 53 | 62,909 | 40.38 | 194.52 |
| MIRACL XL | 8 | 87 | 104 | 4 / 34 | 87,022 | 39.01 | 173.55 |
| MIRACL XL | 15 | 90 | 112 | 1 / 23 | 88,463 | 57.64 | 269.63 |
| MIRACL XL | 16 | 92 | 114 | 1 / 21 | 89,416 | 55.95 | 279.00 |
| MIRACL XL | 31 | 100 | 129 | 0 / 5 | 96,496 | 62.91 | 277.91 |
| MIRACL XL | 32 | 103 | 134 | 0 / 0 | 97,100 | 62.12 | 276.17 |

Each question ran once per cap against stored Gemma vectors. These timings exclude inference. Counts measure hits in the evidence delivered by `--evidence auto --limit 3 --budget 4096`. Gains and losses are paired against a cap of 32. No new answers were generated for this comparison.

At 15 candidates, the Hit@3 change on 460 KorQuAD questions was +0.43 percentage points (95% interval −1.09 to +1.96). Searching 1,486,752 Korean MIRACL passages yielded −10.33 points (−15.02 to −6.10). The 5,000 bootstrap samples resampled 115 articles and 213 queries respectively. The intervals are descriptive, without multiple-comparison adjustment.

At 32, all 673 outputs matched the previous binary on the same vector cache. Two MIRACL outputs differed from the earlier live query-vector run. One changed rank and aggregate Hit@3 was unchanged. Candidate counts, pre-disclosure ranks and intervals (`results/candidates.csv`) · Cross-check (`results/candidate-check.csv`)

## How much time does reusing a connection save?

One process streamed 40 questions over 35 synthetic documents. All 42 embedding calls and 40 Jev-shaped checks shared one HTTP connection with separate dummy credentials. Output bytes matched in every run. Each row reports medians over 24 pairs in alternating order. The paired saving is the median of within-pair differences. The first two rows change only the number of idle connections allowed.

| Control | Before ms | After ms | Paired saving ms | Faster pairs |
|---|---:|---:|---:|---:|
| Zero vs two idle connections (`results/connections-control.csv`) | 229.81 | 214.17 | 16.83 | 21/24 |
| Zero vs two, thread per connection (`results/connections-control-threaded.csv`) | 277.46 | 216.98 | 52.14 | 24/24 |
| Previous client vs pooled client (`results/connections-serial.csv`) | 246.13 | 214.60 | 28.14 | 24/24 |
| Previous client, thread per connection (`results/connections.csv`) | 283.37 | 211.24 | 71.86 | 24/24 |

Use the single-worker server as the primary control. Times include CLI startup, local lookup and parsing. This loopback fixture excludes inference, TLS, Internet latency and API fees. A separate CLI process per query or a gateway that closes the connection changes the result. [Reproduce the test](REPRODUCE.md)

## SQLite and vector I/O

The client decodes typed vectors directly, reads SQLite values from borrowed rows and uses a write-ahead log for the local vector cache. A stream issued 32 distinct queries against 35 synthetic documents, then replayed the queries four times. Each process handled 160 queries and made 34 mock HTTP requests.

| Vector shape | Before ms | After ms | Extra exit time | Files while open | Files after exit |
|---|---:|---:|---:|---:|---:|
| Gemma-shaped 768 | 278.34 | 180.40 | +4.11 ms | 774 KiB | 296 KiB |
| Qwen-shaped 1,024 | 276.59 | 183.50 | +4.07 ms | 760 KiB | 296 KiB |

Elapsed time includes shutdown. These are medians over 24 alternating pairs. Both shapes finished faster in all 24 pairs. The prior median file size was 296 KiB both before and after closing. WAL sidecars need extra space while the cache is open. This mock measures neither inference nor model quality. The 64 stored vectors and every returned page matched byte for byte in each run.

Decoding (`results/embedding-io.csv`) · Journaling (`results/embedding-journal.csv`) · Through exit (`results/embedding-stream.csv`) · Paired contrasts (`results/embedding-contrasts.csv`)

## Can the agent open just one folder?

The same 8 entries at the root of 1,486,752 documents took a median **1.20 ms** in a warm stream. Reading all metadata and then trimming the response took **7,028.24 ms**. Each build returned the same 209 bytes. Pagination changes the cost of producing that page. It does not make an already short response any shorter.

![Time and peak RSS for a page of eight entries, across five corpus sizes](results/tree.svg)

| Documents | Full walk p50 ms | Page p50 ms | Page p95 ms | Peak MiB before | Peak MiB after |
|---|---:|---:|---:|---:|---:|
| 1,000 | 4.24 | 0.37 | 0.46 | 13.42 | 11.91 |
| 10,000 | 41.82 | 0.37 | 0.43 | 24.04 | 11.84 |
| 100,000 | 439.94 | 0.33 | 0.58 | 110.56 | 11.64 |
| 500,000 | 2,330.12 | 0.81 | 0.88 | 498.27 | 11.76 |
| 1,486,752 | 7,028.24 | 1.20 | 5.37 | 1,454.48 | 12.11 |

Two sessions in opposite order per build and size. Each read the root, a child and a missing folder in sequence, once to start and five more times for timing. All 180 paired pages, including startup, matched byte for byte. On XL the first stream response took 7.31 ms with paging and 7,414.79 ms before. Warm child medians were 0.62 and 304.39 ms. Peak RSS is the highest process high-water mark observed across both sessions. This excludes index creation and file validation before timing. The test uses partitioned wiki folders. A single flat folder may require scanning many paths to find its subfolders.

Raw pages (`results/tree.csv`) · First response, p50, p95 and peak RSS (`results/tree-summary.csv`) · [How to reproduce](REPRODUCE.md)

## What changes when the shortlist stays at 32?

On 1,486,752 Korean MIRACL passages, we alternated which build started first and which ran each query first. Each condition has 213 questions × 3 shuffled passes × 2 launch orders. The cache already held the remote vectors. These numbers measure the retrieval stream and exclude live embedding, answer generation and the time the agent spends thinking.

| Path | Median ms | p95 ms | Sum across 1,278 queries | Peak MiB |
|---|---:|---:|---:|---:|
| Remote, 32 candidates | 49.79 → 37.59 | 252.58 → 225.69 | 106.26 → 79.36 s | 101.5 → 108.8 |
| BM25, 32 results | 48.08 → 35.59 | 250.42 → 221.25 | 103.50 → 76.34 s | 99.3 → 106.1 |
| BM25, 3 results | 28.48 → 28.55 | 110.77 → 87.38 | 49.07 → 46.03 s | 94.8 → 97.7 |

All 3,834 pairs matched on serialized output and ordered BM25 traces at the displayed precision. The wider path read fewer postings. The median for three results barely moved. Peak memory rose for every condition. The stream can keep up to 4 MiB of encoded posting data, with additional allocation overhead. That bound applies only to retained data. Other tables, allocator capacity and the SQLite page cache also contribute to peak RSS.

Measurements and signatures (`results/postings.csv`) · Timing and memory (`results/postings-contrasts.csv`) · [Search behavior](../docs/Search.md)

## CPU startup and repeated searches

![Process startup and the repeat pass with a bounded cache](results/local.svg)

We tested Linux x86-64 release builds with two encoder threads. On the pinned local Qwen model, the loader can read weight ranges from the original file. If the model layout or platform is unsupported, loading follows the ordinary file path. Each of 48 paired launches produced identical JSON and matching bytes for all 240 newly encoded vectors. The operating system could cache files. No OS cache flush or network download was timed.

| Starting state | Pairs | Median load | Median first result | Median peak RSS | Faster pairs |
|---|---:|---:|---:|---:|---:|
| Eight documents and query to encode | 24 | 1,452 → 427 ms | 11.22 → 10.13 s | 991 → 729 MiB | 19/24 |
| Document vectors available | 24 | 1,466 → 425 ms | 2.07 → 1.03 s | 956 → 615 MiB | 24/24 |

A separate experiment changed how the 128-slot SQLite query cache handles collisions. All responses matched. The initial 256 Gemma searches took 101.73 vs 102.17 s. Savings came on a second pass through the same inputs in a new process. With a 256-query prefill, Gemma re-encoded 56 of 128 repeated questions in the earlier build and zero in the new one. The sample does not predict reuse in a stream of unrelated questions.

Startup (`results/startup.csv`) · Initial and repeat passes (`results/reuse.csv`) · [Search implementation](../docs/Search.md)

### What happens near the cache limit?

When the first eight probes are full, the lookup checks the rest of the 128 slots for a matching digest or a free slot before eviction. Replaying 128 distinct questions twice on Gemma cut repeat encodes from 26 to zero. Across 256 requests, elapsed time fell from 12.83 to 0.36 seconds. First-pass totals were about 103.5 seconds on both builds. With 144 distinct questions, 83 of 288 repeats required inference before the change and 72 after it. The total fell from 36.64 to 32.30 seconds. Every paired response was identical. All passes (`results/overflow.csv`)

### Which work remains after a cache hit?

We split 460 KorQuAD questions into four windows of at most 128. Each window used a fresh copy of the decision cache. Without query vectors, median search took 399.04 ms. A new process repeating the window with vectors already present took 11.14 ms at the median. No API keys were available. This is a repeat workload on a fixed catalog. A new question still needs an embedding.

We then alternated two Linux builds on those warm windows. With `--stream --stable-index`, the CLI can keep a verified graph page per model and reuse normalized document vectors. It releases both with the stream. The table counts two batches, four rounds per batch, and four streams per round for each build. Request times include the first request in each stream. The same 460 questions recur eight times.

| Same fixed catalog | First p50 ms | All p50 ms | p95 ms | Total s | Median peak KiB |
|---|---:|---:|---:|---:|---:|
| Reload for each query | 37.00 | 11.47 | 40.82 | 62.47 | 22,120 |
| Reuse within stream | 37.42 | 7.32 | 30.71 | 42.90 | 22,926 |

Each build returned the same bytes on all 3,680 comparisons. The two batches had different system load. Their medians fell from 10.94 to 7.05 ms and from 21.06 to 13.93 ms. Avoid this flag on live files. Window measurements (`results/route-windows.csv`) · Summary (`results/graph-summary.csv`) · Paired rounds (`results/graph-batches.csv`) · Timings (`results/graph-timings.csv`) · [Reproduce](REPRODUCE.md)

## When links help

MuSiQue uses a fixed budget of five passages. The test creates links from mentions of other titles within each question’s candidates. The first two ranked candidates stay in place. The remaining slots can be filled by linked documents, then by the original ranking. We counted each question once across nine cohorts, 360 questions each requiring two, three or four pieces of evidence.

| Choice | Complete / 1,080 | At least one | JSON tokens |
|---|---:|---:|---:|
| BM25 | 75 | 962 | 788,689 |
| One new link | 146 | 946 | 846,060 |
| Two new links | 150 | 935 | 880,963 |
| All remaining slots | 150 | 926 | 899,305 |

The two-link cap gained 80 complete sets and lost five. Most gains came from two-hop questions. Cohorts 1–8 had already been examined. In the additional 120-question cohort, BM25 completed nine cases, the one- and two-link caps each completed 17. Synthetic title links and repeated cohorts limit generalization to real wikis. The outcome here is evidence coverage only.

In three rotated rounds the median of per-round p50 times for unrestricted link expansion fell from 3.90 to 3.56 ms when the request reused loaded passages. Ordered results and token counts matched. A request retains at most 128 KiB for this reuse.

Coverage by hop count (`results/link-limits.csv`) · Timing rounds (`results/links.csv`) · [Reproduction](REPRODUCE.md) · SHA-256 (`results/SHA256SUMS`)

## Evaluate an agent on your own work

Use the same task archive, model, tool permissions, budgets and tests. Compare an unchanged workspace with one that adds the two lines from [the agent hook](../docs/Agents.md). Keep mandatory document reads and approval stops. Include runs where the agent never called the CLI. Separate the first attempt, review time and cumulative completion. Track whether an empty search led to a second tool call. An outline alone does not show that a task was solved.

[Protocol](../docs/Benchmarks.md) · [Earlier BM25, Kiwi, dense retrieval and hybrid baselines](QA.md) · [Contribute](../CONTRIBUTING.md)
