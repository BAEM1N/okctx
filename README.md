# okctx

[![CI](https://github.com/BAEM1N/okctx/actions/workflows/test.yml/badge.svg?branch=main)](https://github.com/BAEM1N/okctx/actions/workflows/test.yml)　[한국어](README.ko.md)

## Introduction

**okctx is a local Rust CLI that helps coding agents find evidence in Markdown.** After a deployment, an agent may need to check whether the running build matches the release tag. One section of a checklist can answer that question, even in a wiki with thousands of pages.

okctx separates ranking from reading. An agent can open a known section directly, or read additional sources when the leading candidates are close. Keyword search runs without an API key, model download or background service.

- **Build knowledge.** Keep project and personal notes in [OKF Markdown](#use-in-your-project). Titles and descriptions support retrieval. The body remains the source to cite.
- **Retrieve evidence.** [Choose a search method](#how-it-works) or let the CLI route queries locally.
- **Connect an agent.** Add [two lines of instructions](#connect-a-coding-agent) for Codex or Claude Code.
- **Evaluate.** [Compare the same queries](#evaluation) on rank, evidence delivered, tokens and time.

[Install](#installation) · [Documentation](https://baem1n.dev/okctx/) · [GitHub Wiki](https://github.com/BAEM1N/okctx/wiki) · [Releases](https://github.com/BAEM1N/okctx/releases)

## Two design goals

1. Keep the Rust CLI lightweight. Use OKF metadata to find candidates, then read only the sections the agent needs.
2. When enabled, use embeddings to reorder candidates and a decision model to decide whether another passage is worth reading. Evaluate both goals on the same questions, including latency, tokens and answer quality.

## Choose features

> Ask your agent to “Read [SETUP.md](SETUP.md), show recommended okctx settings and costs, ask only what you need, then wait for my approval before installing.”

Use `okctx agent setup` for interview guidance and `okctx setup --plan` for a read-only preview. In `okctx setup`, enter comma-separated numbers to toggle the displayed choices. Press Enter to review and `y` to apply.

| Number | Option | Effect |
|---|---|---|
| 1 | Local embeddings | Choose Gemma, Qwen or both |
| 2 | Remote Decision | Send queries to the configured gateway |
| 3 | Handoff | Add session resumption to agent instructions |
| 4 | Review | Check changed inputs, missing links and duplicates before closing |
| 5 | Grep index | Build local filters on first use for repeated literal searches |

```sh
okctx setup --yes --embedding off --decision off --handoff on --review on
okctx init
okctx agent hook
```

Preview imports with `init`. Import a reviewed file with `okctx init --from README.md --write`. Copy the two hook lines into AGENTS.md or CLAUDE.md. Regenerate them after changing your choices. [Session workflow](docs/Agents.md)

## How it works

Markdown is the source of truth. SQLite stores metadata, term frequencies and optional embeddings. Normal searches reindex changed files only.

```mermaid
flowchart LR
  A["Project and personal notes"] --> B["Local SQLite index"]
  B --> C["Ranked candidates"]
  C --> D["Titles and outline"]
  D --> E["Selected section"]
  C --> F["Bodies within budget"]
  F -->|More evidence needed| G["Next candidate"]
```

| What the agent knows | Method | What to read |
| --- | --- | --- |
| Document and heading | `context --focus` | Matching section |
| Title or tag | `--mode bm25` | IDs and titles |
| Words that may appear anywhere in the page | `--mode body` | IDs and titles, from a local full-text index |
| Meaning, but different vocabulary | `--mode semantic` | One or more passages based on score gaps |
| Filename or service identifier | `--mode hybrid` | Candidates ranked by terms and vectors |
| Part of a file name or path | `find` | Document IDs |
| Literal text inside a page | `grep` | Matching lines |

### Example

From the source or extracted ZIP root, find the [release checklist](okf/release.md) and read only its version check.

```console
$ okctx search deploy --scope project --mode bm25 --compact
[["project:release.md","Verify a release"]]

$ okctx outline project:release.md --json
[[1,1,"Verify a release"],[2,2,"Check the version"],[3,2,"Check service health"]]

$ okctx read project:release.md 2
## Check the version

Compare the running build ID with the release tag. If they differ, pause the rollout.
```

### Adapt retrieval and reading to the question

Use a build from `main` with embeddings installed. These options are newer than v0.4.0.

```console
$ okctx context "Is the deployed service healthy?" --scope project --mode adaptive --evidence auto --limit 3 --budget 4096 --explain
```

`adaptive` uses BM25 for exact titles or tags, hybrid for identifiers and semantic search otherwise. If local inference is unavailable, it warns and falls back to BM25. It makes no remote decision call.

`--evidence auto` stops at the first gap of at least 0.04 between adjacent semantic scores. This heuristic can miss evidence. Pass `next` as `--offset` to continue, or use `--evidence all` for broader coverage. Add `--exact` to bypass HNSW. [Search rules](docs/Search.md) · [Budget and pagination](docs/Context.md)

For repeated queries, use `okctx context - --stream --mode semantic --scope project --decision off`. Send one JSON string per line. On an M1, median time went from 775 ms per new process to 145 ms for subsequent queries. The first streaming call still took 749 ms. For linked sources, try `--evidence all --follow-links 1`. Use `--mode cascade` to embed a BM25 shortlist of up to 32 pages at the usual limits.

### Bounded retrieval in the source build

- `--mode staged` scores up to eight BM25 candidates locally, or more if requested. With a limit of one, a unique title match in the shortlist skips inference. Use `--mode cascade` for a larger pool of 32.
- `--mode remote` explicitly sends the query and up to 32 candidate titles and descriptions to an OpenAI-compatible embeddings endpoint. Set `OKCTX_EMBEDDING_URL` and `OKCTX_EMBEDDING_KEY` separately. `OKCTX_EMBEDDING_MODEL` accepts `embeddinggemma-2` (default) or `qwen3-embedding-0.6b`. SQLite caches vectors by endpoint, model and input. Use `--refresh` if a model changes behind an alias.
- Use `--stable-index` with `--stream` only on immutable bundles. After the first normal lookup per root, the stream skips periodic filesystem checks. Restart the stream after editing files.
- `--evidence cautious` keeps close candidates with a local rule. `--evidence gated` uses the same rule and asks Jev only when the score gaps leave room to shorten the list. It can send the query and up to 1,200 characters of the first passage to Jev using `LITELLM_BASE_URL` and `LITELLM_API_KEY`. Comparison questions retain multiple sources. The verdict cache expires after one hour. Use `--evidence auto` to avoid external evidence checks.

```sh
okctx context "release checklist" --scope project --mode bm25 --limit 3
okctx context "release checklist" --scope project --mode staged --evidence auto --limit 3 --budget 4096
# Opt in to remote embedding and evidence checks for approved content only.
okctx context "release checklist" --scope project --mode remote --evidence gated --limit 3 --budget 4096
```

Without `--tokenizer`, the CLI counts UTF-8 bytes including the JSON envelope. Keep the default 500 for titles and short sections. For `[id, null]`, request the outline and read the relevant section. The ID alone gives no supporting evidence.

## Evaluation

[Benchmark guide and CSVs](bench/README.md) · [How to measure agent work](docs/Benchmarks.md) · [Earlier studies](bench/FOLLOWUP.md)

The `bench/results/` CSV files named below are inside the [benchmark data ZIP](https://github.com/BAEM1N/okctx/releases/download/v0.4.0/okctx-benchmarks-20261230.zip).

### Open the first page of a large wiki

For a 1,486,752-document wiki, the first eight entries occupied 209 bytes in both builds. Reading one level through SQLite cut the warm median from **7,028 ms to 1.20 ms**. Process peak RSS fell from 1,454 to 12 MiB. Each build ran ten warm reads per size in two sessions. Index construction and initial validation are excluded. Folder layout matters.

![Time and peak memory for the first eight entries across five wiki sizes](bench/results/tree.svg)

Raw measurements (`bench/results/tree.csv`) · First response and p95 (`bench/results/tree-summary.csv`) · [Reproduction](bench/REPRODUCE.md)

With 32 cached remote candidates, median retrieval fell from 49.79 to 37.59 ms while peak memory grew by about 7 MiB. For three BM25 results the median stayed near 28.5 ms. See the paired comparisons (`bench/results/postings-contrasts.csv`).

### Local embeddings on a CPU

With document vectors ready, a fresh Qwen process answered its first lookup in **1.03 s** at the median, down from **2.07 s**. Median peak RSS fell from **956 to 615 MiB**. With eight documents still to encode, the same change saved about one second on an eleven-second request. These separate samples each contain 24 pairs. All 240 regenerated vectors and all 48 JSON response pairs matched byte for byte.

![Local CPU measurements for first searches and repeated Gemma and Qwen queries](bench/results/local.svg)

The last two rows measure a separate change to the 128-slot query cache. They replay the same questions in a new process. The first Gemma pass was about 0.4% slower. Process timings (`bench/results/startup.csv`) · Cache measurements (`bench/results/reuse.csv`)

At capacity, using all 128 slots avoided 26 repeat encodes across two Gemma runs. With 144 distinct queries, 72 of 288 repeats still needed inference. In separate tests with warm query and decision caches, reusing the graph and document vectors within a fixed stream cut median lookup from **11.47 to 7.32 ms**. All 3,680 response pairs matched. The first request remained around 37 ms and median peak RSS increased by 806 KiB. Cache pressure (`bench/results/overflow.csv`) · Stream timings (`bench/results/graph-summary.csv`)

### When to read more

- **Multiple sources.** On 1,080 MuSiQue questions, following up to two links from the leading two results increased complete evidence sets from 75 to 150. Questions with any supporting evidence fell from 962 to 935. Use this option for tasks that require several sources. Coverage and tokens (`bench/results/link-limits.csv`)
- **Candidate budgets.** With cached Gemma vectors, 15 candidates delivered evidence for 383 of 460 KorQuAD questions, versus 381 with 32. On 213 Korean MIRACL questions the same change dropped coverage from 134 to 112. The default stays at 32. Six limits and paired changes (`bench/results/candidates.csv`)

- **Optional decisions.** We generated 1,380 independent answers on 460 KorQuAD questions. Auto scored 318 exact matches, Jev 323, and Jev with a 2 KiB minimum 315. The five net wins over auto came from identical inputs. The minimum cut judge calls from 93 to 25. Neither timing nor exact match showed a clear gain. [Tokens, elapsed time and uncertainty](bench/README.md#what-happens-when-every-question-runs-end-to-end)

### Does choosing a search method per question help?

On 460 KorQuAD questions, fixed hybrid search returned the gold passage in the top three 400 times and produced 333 exact answers. With Jev choosing the method, those counts were 397 and 332. The router won two answers and lost three. Median lookup grew from 428 to 623 ms. Adaptive search used 598,829 generation tokens for 329 exact answers, versus 738,441 for fixed hybrid. Identical ordered inputs shared one answer. [All six conditions, costs and paired changes](bench/README.md#choosing-a-search-method)

**When live decisions are already needed**, a separate paired test of `--overlap-routing` cut median lookup from 638 to 414 ms and p95 from 724 to 460 ms. The CLI encoded the current query while waiting for its route. Each arm scored 332 exact matches using previously verified answers. All 459 speculative vectors were used in this sample. Keyword-heavy traffic can waste CPU, so this remains opt-in. Timings (`bench/results/overlap.csv`) · [When to enable it](docs/Decision.md)

### Reading depth and model cost

Across **1,486,752 Korean MIRACL passages**, median BM25 time to return three bodies fell from 132.18 to **32.30 ms**. All 639 warm response pairs matched byte for byte. In a separate reading-depth test, opening the first body after three titles saved 43.5% of JSON tokens. Restricting reading to the first hit reduced the number of questions with relevant evidence from 83 to 65.

![BM25 latency and tokens saved by opening just the first hit across five Korean MIRACL corpus sizes](bench/followup/scale.svg)

In an earlier run we reused answers for matching inputs on the **same 460 KorQuAD questions** with omp and DeepSeek V4.1 Flash Eco, excluding earlier questions and their gold paragraphs. Local Gemma reranks eight candidates. Remote Gemma and Qwen rerank 32.

| Method | Gold sent | Exact / 460 | Generation tokens | Lookup s | Generation s |
|---|---:|---:|---:|---:|---:|
| BM25 · 3 | 370 | 306 | 806,963 | 1.1 | 1,358.8 |
| Local Gemma · auto | 383 | 325 | 589,579 | 184.3 | 1,484.1 |
| Gemma · 3 | 400 | 331 | 834,598 | 3.6 | 1,745.5 |
| Gemma · auto | 391 | 334 | 629,652 | 2.9 | 1,666.0 |
| Gemma · cautious | 394 | 335 | 672,213 | 2.0 | 1,722.6 |
| Gemma · gated v2 | 394 | 335 | 632,014 | 24.2 | 1,660.8 |
| Qwen · 3 | 395 | 333 | 807,541 | 4.2 | 1,511.3 |
| Qwen · auto | 362 | 312 | 556,082 | 2.6 | 1,437.2 |

Gemma auto produced 28 more exact answers than BM25 using 22.0% fewer generation tokens. The exact-match difference was +6.09 pp (95% interval +2.61 to +9.57). Summed generation time rose from 1,359 to 1,666 seconds.

With the same local score rule, 104 Jev judgments saved 10.9% of body tokens and 6.0% of generation tokens. Both policies produced 335 exact answers. Summed lookup time rose from 2.0 to 24.2 seconds. The exact-match difference was +0.00 pp (95% interval -0.65 to +0.65), resampling by article. Compared with auto, which uses a different score rule, gated Jev gained one exact answer and used 2,362 more generation tokens.

Across all methods, 2,162 unique answers took about 49 min 49 s with up to three concurrent workers. The table sums individual request times. We timed retrieval and generation separately, precomputed remote vectors and reused identical answer inputs. Generation tokens include input, cache and output. Embedding and judge tokens are excluded. [All 16 methods, intervals, live lookups, startup and multi-source tests](bench/FOLLOWUP.md) · [Reading-depth measurements](bench/SCALE.md)

### Resuming Rust maintenance work

We asked omp with DeepSeek V4.1 Flash Eco to select a repair for four masked Rust fragments from okctx. Each patch had a compiled regression test. The staged workflow followed a handoff to a linked contract section.

| Context | Tests passed | Total model tokens | Median context lookup | Median lookup + generation |
|---|---:|---:|---:|---:|
| Code only | 3/4 | 4,834 | <0.01 ms | 7.06 s |
| All notes | 4/4 | 19,719 | 6.59 ms | 5.92 s |
| Handoff → section | 4/4 | 4,487 | 188.94 ms | 4.37 s |

The four CLI calls added local latency. They used 77.2% fewer model tokens overall than sending the complete notes. This is a controlled patch-selection pilot with scripted navigation. [Method](bench/QA.md) · [12 observations](bench/dev-tasks.csv)

### Korean Wikipedia retrieval

One question per KorQuAD dev article, 140 total. The larger collection adds 9,251 Ko-StrategyQA distractors to the same 964 passages. Each pair shows **Hit@1 / Hit@3 counts**. The last two columns are medians on 10,215 pages.

| Method | 964 pages | 10,215 pages | Body tokens | ms |
|---|---:|---:|---:|---:|
| BM25 (words) | 60 / 70 | 51 / 65 | 774.5 | 39.44 |
| BM25 (Kiwi) | 95 / 112 | 84 / 104 | 914 | 66.93 |
| SQLite FTS5 trigram | 79 / 101 | 74 / 94 | 896.5 | 1.43 |
| okctx BM25 | 96 / 115 | 84 / 107 | 928 | 1.76 |
| Semantic (HNSW) | 103 / 120 | 96 / 114 | 1012.5 | 174.29 |
| Semantic (exact) | 103 / 120 | 97 / 115 | 1012.5 | 296.25 |
| Hybrid | 107 / 122 | 103 / 118 | 972 | 176.68 |
| Hybrid RRF | 104 / 123 | 99 / 116 | 955 | 181.19 |
| Cascade | 105 / 122 | 99 / 117 | 983.5 | 143.93 |
| Adaptive | 103 / 120 | 96 / 114 | 1012.5 | 185.22 |
| Adaptive + auto | 103 / 120 | 96 / 114 | 550 | 186.22 |

The first three rows are in-process Windows baselines. okctx uses a warm Mac CLI stream. Compare hits across methods and latency within each environment. Time covers the shortlist except for auto, which reads bodies. Tokens count up to three Markdown bodies with the Qwen tokenizer. Auto reports delivered coverage. All adaptive queries routed to semantic search.

### Answer quality

On 24 of these questions against the 964-page collection with omp and DeepSeek V4.1 Flash Eco, exact answers rose from 7 without retrieval to 18 with BM25 or cascade. Adaptive auto used 30,738 total model tokens versus 40,931 for adaptive with three passages. Exact matches fell from 17 to 16 and median generation time rose from 5.47 to 7.93 seconds. These are small, separate trials.

[All 192 answers scored, Jev routing and MuSiQue results](bench/QA.md) · [Raw metrics](bench/qa/) · [Offline report](bench/qa_report.py)

### Controlled example with 40 notes

We tested 40 natural questions and 40 short queries against 40 Korean and English notes. Each method uses the same CLI to rank up to three candidates and return Markdown in one call. **Evidence sent** counts first responses containing the target passage.

| Retrieval / policy | Hit@1 | Hit@3 | Evidence sent | Tokens p50 | ms p50 | ms p95 |
|---|---:|---:|---:|---:|---:|---:|
| Naive RAG · dense | 74 | 80 | 80 | 101.5 | 65.88 | 87.58 |
| BM25 | 38 | 47 | 47 | 58 | 53.30 | 110.55 |
| Hybrid | 55 | 74 | 74 | 100 | 70.03 | 98.31 |
| okctx · first | 74 | 80 | 74 | 45.5 | 69.60 | 109.17 |
| **okctx · auto** | 74 | 80 | 80 | 54 | 68.06 | 115.13 |
| okctx · all | 74 | 80 | 80 | 101.5 | 69.50 | 106.91 |

**Across all 80 responses**, automatic reading used 5,333 tokens versus 8,393 for all candidates in the same ranking. It sent the target passage 80 times using **36.5% fewer tokens**. Reading only the first result sent it 74 times.

The first three methods send all retrieved passages. The last three hold `--mode adaptive` fixed and vary how much to read. The router selected semantic search on 80 of 80 queries. Auto had a 27.55 ms higher p95 than dense retrieval. The measured benefit here was lower token use.

We timed Windows process startup through file reads and JSON output with embeddings cached. Tokens count actual stdout using the Qwen tokenizer. p50 is the median and p95 is the 95th percentile. Empty results count. Initial embedding, follow-up calls and answer generation are excluded. [Protocol](RELATED.md) · [480 observations](bench/evidence.csv) · [Offline checks](bench/evidence_report.py)

### Agent timing

When you know the title and heading, try `okctx context "Verify a release Check the version" --scope project --focus --decision off`. In six synthetic lookups using omp with DeepSeek V4.1 Flash Eco, median tool calls fell from 3 to 1, total tokens from 7,442 to 3,475.5 and completion time from 8.64 to 7.97 seconds. This small pilot used exact names. [Measurements and reproduction](RELATED.md)

## Local search latency

### Trigram postings and change detection

For repeated searches use `--engine indexed`. okctx intersects the relevant SQLite bitmaps and checks matches against Markdown. Existing filters convert on first use.

```sh
okctx grep "build ID" --engine indexed --explain
okctx watch --once
okctx watch --scope project
```

`--once` compares sizes and modification times once. The last command monitors edits, additions, renames and deletions in the foreground. Search from another terminal. Changed body filters rebuild at the next indexed query. [Usage](docs/Search.md)

Compared with the per-document filters in `5e9b8e4` on 10,215 documents. Times are in ms, lower is faster.

| Host | Median | Time saved | p95 | First build | Samples |
|---|---:|---:|---:|---:|---|
| Linux (WSL2) | 10.12 → 4.17 | 58.8% | 12.18 → 6.00 | 296 → 240 | [CSV](bench/trigram-linux.csv) |
| macOS (M1) | 14.47 → 8.16 | 43.6% | 15.48 → 9.60 | 224 → 259 | [CSV](bench/trigram-mac.csv) |
| Windows x64 | 59.32 → 54.65 | 7.9% | 73.15 → 69.92 | 1,018 → 1,303 | [CSV](bench/trigram-win.csv) |

Eight literals over five rounds yielded 40 matching pairs of top-five results per host. First builds were measured once per arm after metadata warmup and took longer on Mac and Windows. [Method and replay](RELATED.md#indexed-grep-replay)

### Earlier SQLite optimization

This first experiment measures SQLite and literal search changes before parallelism. The next section covers the current reader.

Median on Apple M1 with 10,215 KorQuAD wiki documents against `85b52c5`. We alternated 140 BM25 questions on warm streams and ran eight grep literals twice each in fresh processes. The top eight BM25 rows and top five grep matches agreed across versions.

| Search | Previous | Updated | Warm filter |
|---|---:|---:|---:|
| SQLite BM25 | 1.703 ms | 0.729 ms | — |
| Body grep | 68.57 ms | 15.93 ms | 14.79 ms |

Building filters on an existing index took 480 ms. Maximum grep latency was 302 ms after the change and 15.8 ms with warm filters. These single-machine timings exclude answer generation. [Samples](bench/local-search.csv) · [Replay](bench/local_search.py) · [Fixture](bench/QA.md)

### Built-in Rust search vs ripgrep

The native engine streams Markdown lines and stops at the first body match. Small requests probe up to 32 paths before parallelizing. Path order is preserved. The first comparison below measures the initial parallel reader. Try `okctx grep "deploy" --threads 1 --explain` for serial execution.

**First five matches, median ms**. Previous is `050e7ee`. Indexed uses warm filters.

| Host | Docs | Queries | Previous | Current | Indexed |
|---|---:|---|---:|---:|---:|
| Mac M1 | 128 | All | 8.55 | 8.20 | 6.70 |
| Mac M1 | 10,215 | 한국 · 서울 | 8.93 | 9.20 | 14.91 |
| Mac M1 | 10,215 | Rare · absent | 239.69 | 99.42 | 14.50 |
| Windows x64 | 128 | All | 176.96 | 127.13 | 79.97 |
| Windows x64 | 10,215 | 한국 · 서울 | 101.67 | 116.77 | 124.20 |
| Windows x64 | 10,215 | Rare · absent | 8,873.59 | 2,597.64 | 88.54 |

| Full scan (10,215 docs) | Previous | Current | Standalone ripgrep |
|---|---:|---:|---:|
| Mac M1 | 178.42 ms | 99.00 ms | 100.65 ms |
| Windows x64 | 8,203.07 ms | 2,049.00 ms | 1,089.64 ms |

The first five matches for common terms were slightly slower on both hosts. Windows full scans took 1.70–2.75 seconds with the new reader. Full scans were close on Mac. Standalone ripgrep was faster on Windows. It skips OKF validation and JSON snippets. The `--engine rg` adapter passes eligible paths in batches and incurs different costs. [Earlier adapter tests and replay](RELATED.md#comparing-grep-backends)

Same KorQuAD + Ko-StrategyQA fixture. Four literals (한국, 서울, 이순신 and a miss), three rounds on Mac and two on Windows. Timed through output capture in fresh processes. Checked snippets across versions and first body line numbers against rg. This small sample supports within-host comparisons only. [Mac CSV](bench/workers-mac.csv) · [Windows CSV](bench/workers-win.csv) · [ripgrep 16.0.0](https://github.com/BurntSushi/ripgrep/releases/tag/16.0.0) · [Python](bench/grep_compare.py)

### Linux and macOS file I/O

We replayed full scans of 10,215 documents in one folder and in a three-level hierarchy. The reader opens paths relative to the bundle directory, uses file sizes to avoid extra reads and caps default concurrency at four instead of eight. Medians in ms against `a05de95`.

| Host | Folder depth | Previous | Current | Standalone rg | Time saved | Samples |
|---|---:|---:|---:|---:|---:|---|
| Linux (WSL2) | 0 | 31.86 | 28.90 | 13.99 | 9.3% | [CSV](bench/unix-linux.csv) |
| Linux (WSL2) | 3 | 38.27 | 29.51 | 13.93 | 22.9% | [CSV](bench/nested-linux.csv) |
| macOS (M1) | 0 | 98.85 | 72.68 | 100.68 | 26.5% | [CSV](bench/unix-mac.csv) |
| macOS (M1) | 3 | 98.86 | 77.05 | 107.77 | 22.1% | [CSV](bench/nested-mac.csv) |

Five rounds of four literals with result and order checks. Linux used the WSL2 filesystem and rg 14.1. Mac used rg 16.0. Standalone rg skips OKF validation and JSON snippets. Compare versions within each host. [Replay](RELATED.md#unix-file-access)

## Wiki scale benchmark

![Median BM25 latency, tokens and top-eight hits before and after SQLite indexing at 3,593 and 17,629 pages](bench/wiki.svg)

The chart compares the two builds around the initial SQLite rollout. With 4.9× as many pages, the median shortlist stayed at **124 tokens**. On 17,629 pages, median search time fell from **405.73 to 134.28 ms** while the top eight contained a supporting title for 252 of 300 questions. These figures exclude page reads and inference. [Raw measurements](bench/speed.csv)

In a separate Windows run on 17,629 pages, optimizing SQLite reads reduced median search time from **62.60 to 59.28 ms** and median peak working set from **11,592 to 10,430 KiB**. All 300 ordered shortlists matched. [Measurements](bench/system.csv)

## Connect a coding agent

Run `okctx agent hook` and append its two output lines to `AGENTS.md` or `CLAUDE.md`. The CLI leaves existing instructions untouched.

For a project that already has Markdown documentation, run `okctx agent hook --markdown docs --if-present` from the project root. Choose a directory that contains relevant material. Try `okctx context --markdown docs project:` to see the IDs the agent can use. [Read existing Markdown](docs/Markdown.md) Leave existing instructions unchanged if the command prints nothing.

Add `--map-bytes 500` to include sample folder and document IDs on the second line. The command reads no headings or bodies. Review the paths before sharing. For a small folder, `okctx context --markdown docs "release checks" --semantic-on-miss 32 --tree-on-miss` can retry an empty keyword search with local embeddings only when at most 32 documents are in scope.

Search covers project and personal notes by default. Use `--scope project` to stay in the repository. BM25 handles Korean keywords. Use `okctx grep` for literal body text with the built-in Rust engine. Select [ripgrep](https://github.com/BurntSushi/ripgrep) with `--engine rg`.

## Installation

The instructions below install the release. For adaptive retrieval, run the [installer](INSTALL.md) from a checkout of `main` and select Gemma.

### Windows x64

Download the [Windows ZIP](https://github.com/BAEM1N/okctx/releases/latest/download/okctx-win-x64.zip) and [SHA256SUMS](https://github.com/BAEM1N/okctx/releases/latest/download/SHA256SUMS). Verify the archive, extract it in full, and open PowerShell in the extracted folder.

```powershell
./install.ps1 -Yes -Embedding off -Decision off
$env:Path = "$HOME\.cargo\bin;$env:Path"
okctx --version
```

### macOS and Linux

Install Git, stable Rust, a C/C++ toolchain, and CMake. See the [installation guide](INSTALL.md) for platform prerequisites. These commands build the v0.4.0 release for keyword search.

```sh
git clone --depth 1 --branch v0.4.0 https://github.com/BAEM1N/okctx.git
cd okctx
OKCTX_SKIP_RUNTIME=1 sh install.sh --yes --embedding off --decision off
export PATH="$HOME/.local/bin:$PATH"
okctx --version
```

> **macOS v0.4.0** — [CI](https://github.com/BAEM1N/okctx/actions/runs/52106310824) passed the core tests but failed Gemma inference with Core ML. Use BM25 on that tag. The CPU path on main passed Gemma search on macOS 26.5.2 arm64.

## Use in your project

Create an [OKF v0.3](https://github.com/open-knowledge-format/open-knowledge-format/blob/main/SPEC.md) directory named `okf/` in your repository. Save this example as `okf/rollback.md`.

```markdown
---
type: "Playbook"
title: "Roll back a release"
description: "Restore the last healthy build after a failed deployment."
tags: ["rollback", "deploy"]
---

# Roll back a release

## Before you start

Confirm that the previous image is available and the migration is reversible.
```

```sh
okctx context rollback --scope project --decision off --refresh
okctx context project:rollback.md --section 2 --budget 500
```

The default budget counts UTF-8 bytes of JSON. Supply a local `--tokenizer` for token counts. If the response includes `next`, repeat the command with `--offset` set to that value. See [context budgets](https://baem1n.dev/okctx/context.html).

## Documentation

| Task | Guide |
| --- | --- |
| Configure Codex or Claude Code | [Agent setup](https://baem1n.dev/okctx/agents.html) |
| Capture notes and revise existing knowledge | [Authoring guide](https://baem1n.dev/okctx/authoring.html) |
| Find commands, settings, and cache paths | [CLI reference](https://baem1n.dev/okctx/cli.html) |
| Check links, duplicates, and missing results | [Troubleshooting](https://baem1n.dev/okctx/troubleshooting.html) |
| Compare results or run the benchmarks | [Measurements and reproduction](bench/README.md) · [Related projects](RELATED.md) |

## Contributing

Read [CONTRIBUTING.md](CONTRIBUTING.md) for build and test instructions. Report bugs or suggest features in [GitHub Issues](https://github.com/BAEM1N/okctx/issues).

## License

[MIT](LICENSE). Models and [third-party components](THIRD_PARTY.md) retain their respective licenses.
