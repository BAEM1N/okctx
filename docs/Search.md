# Tune local retrieval and CPU embeddings

[한국어](Search-KO.md)

## Choose what to search

BM25 scores title, tags, path, type and description. Hangul words also produce overlapping syllable pairs. To find an exact phrase inside the body, use grep. It returns the first matching line per document and can use ripgrep.

```sh
okctx search deploy --scope project --mode bm25 --compact
okctx grep "build ID" --scope project --explain
```

## Rank complete documents

`--mode body` ranks by everything in the file, not only the title, tags, path, type and description. Use it when the answer can sit anywhere in a long page, or when descriptions are missing or generic.

```sh
okctx context "rotation interval for tenant keys" --scope project --mode body --limit 5
okctx context "rotation interval for tenant keys" --scope project --mode body --evidence all --limit 3 --budget 20000
```

The first use reads every document once and writes a [Tantivy](https://github.com/quickwit-oss/tantivy) index under `body-v1` in the cache folder. Later searches update only the files that changed. The index holds terms and document numbers, never the text itself, and no model or network access is involved. Titles count three times. The top 100 pages are then reread, and pages where neighbouring query words also sit within four words of each other move up. English words match their inflections, and Hangul uses the same overlapping pairs as BM25.

Add `--snippets` to see why each page matched. Every row carries the best passage, up to 300 bytes, with its line. Read on from there instead of opening the whole page.

```sh
okctx context "who to call when vibration is high" --scope project --mode body --snippets --limit 10 --budget 8000
okctx context project:ops/pumps.md --line 42- --budget 3000
```

When you are unsure of the wording, add up to four alternatives with `--also`. okctx ranks each one and merges them with reciprocal rank fusion, so a page appears once.

```sh
okctx context "who to call when vibration is high" --also "pump vibration escalation contact" --scope project --mode body --snippets --limit 12 --budget 9000
```

An agent that searches repeatedly sees many of the same quotes. With `--no-repeat`, a stream or MCP server shortens a quote it has already returned to `[id,line]`. Use it only when the reader still has the earlier results.

To make it the default, run `okctx config --mode body`. It works with `--under`, `--snippets`, `--evidence`, `--markdown`, streams and `okctx mcp --mode body`. It does not combine with `--focus`, `--rrf`, `--rerank` or `--exact`. Delete the `body-v1` folder to reclaim the space.

## Body search engines

By default, `auto` searches in process with Rust and stops at the requested limit. Compare `--engine rust` and `--engine rg`. Missing rg falls back to Rust. Matches are verified against Markdown bodies.

For a small result limit the native engine tries up to 32 paths sequentially, then scans bounded groups of files with up to four workers on Linux and macOS or eight on Windows by default. Results stay in path order even when later files finish first. Each worker streams lines and stops at the first body match unless building a filter. A group already in progress can read beyond the requested number of results. Use `okctx grep "build ID" --threads 1 --explain` for serial execution. The per-command cap is 1–16 and does not change embedding settings or external rg threads.

Try `okctx grep "build ID" --engine indexed --explain` for repeated queries. The first pass reads the scope and caches a 512-byte filter per document in SQLite. Queries shorter than three UTF-8 bytes bypass filters. External edits may take up to 60 seconds to appear. Add `--refresh` to check immediately. Enable by default with `okctx setup --grep-index on`. Disabling leaves existing filters on disk.

## Trigram postings and local change detection

The indexed engine hashes overlapping three-byte sequences of lowercased UTF-8 body text. Once 128 filters are available, it groups up to 512 documents and reads bitmaps for the query grams. Small batches and recent changes retain per-document filters. Existing filters convert on first use. Hash collisions can yield extra candidates, so okctx verifies lines against Markdown. With `--explain`, `trigram_segments` counts groups and `posting_bytes` counts requested bitmap bytes. Physical disk reads can differ.

```sh
okctx watch --once
okctx watch --scope project --debounce-ms 150
```

The first command compares file sizes and modification times once. The second runs in the foreground and batches filesystem events to update changed metadata and BM25 postings. Search from another terminal using the same cache. Removed documents leave the candidate set immediately after the update. The next indexed search builds missing body filters. Directory moves or reported event loss trigger catalog reconciliation. If a missed edit preserved size and modification time, force a rebuild with `grep --refresh`.

Watch defaults to the project. Select `--scope global` or `--scope both` for other scopes. Only bundles present at startup are watched. Each JSON line reports `ready`, `delta`, `reconciled` or `checked` with a revision. Stop with Ctrl+C. Installation registers no background service.

## Find a file by name

Use `find` when you know part of a file name or path. It returns document IDs without opening any body.

```sh
okctx find release --scope project
okctx find ops/ --prefix --scope project --count
okctx find deploy --markdown docs --limit 10
```

Matching is case-sensitive, and characters such as `*` and `%` are literal. `--prefix` compares only the start of the relative path. `--count` returns the total instead of IDs. To read the next page, pass the returned `next` value to `--offset`. `find` returns the same result as `context --via path`.

With 1,024 or more documents, prepare the path index once. Later searches and watchers update only the ranges that changed.

```sh
okctx watch --once --warm
okctx watch --status
```

`--status` reports the document count and prepared index sizes from the last indexed revision. It does not check the source folder, so it does not show that files are current. If `path_pages` is 0 there is no path index, and `find` scans the path list in SQLite.

Keep a session open for repeated lookups. Send one JSON string per line on stdin and read one response per line.

```sh
okctx find - --stream --watch --scope project
```

With `--watch`, file changes apply to the next request while the session is open. Watching ends when the input closes, and no service is registered. `context - --stream` and `mcp` accept the same flag.

Median time to find a file by part of its name in 50,000 synthetic documents (Linux, prepared index). The earlier build predates the path index.

| How it runs | Earlier | Current |
|---|---:|---:|
| A new command each time | 24.52 ms | 9.88 ms |
| First request in an open session | 23.61 ms | 7.34 ms |
| Request 33 onward in an open session | 8.12 ms | 0.11 ms |

All 14,040 responses matched byte for byte across the two builds. Initial preparation took about 5.4 seconds, and the index file grew by 1.1 MiB. Lookups that were already fast, such as those in a 32-document folder, barely change. Reproduce with `bench/paired_path_streams.py`.

## Search within one folder

```sh
okctx context --markdown docs --under project:ops/ "Release Verify" --focus --cite
okctx watch --markdown docs --once
okctx watch --markdown docs --debounce-ms 150
```

With `--under`, BM25 uses the folder's document count, mean length and term frequencies. Documents elsewhere do not contribute to the score. A prepared catalog reuses its path index and term postings.

`--focus` can open an unambiguous title and heading directly. On demand, SQLite stores compact groups of title candidates. okctx compares the actual titles before selecting a document. A subfolder with at most 64 documents can be checked directly. Measure initial indexing separately from repeat lookups.

For ordinary Markdown, use the same `--markdown` directory with `watch`. Its catalog stays independent of an OKF projection of the same path. Keep the watcher open while editing or run `--once` to reconcile after edits.

## Add semantic search

The CPU runtime and a model are required. Setup persists user preferences and downloads missing weights. Start with two threads. EmbeddingGemma 2 takes about 346 MB to download, Qwen3-Embedding-0.6B about 625 MB. Choosing `both` runs them sequentially and averages cosine similarities. These file sizes do not predict peak memory.

```sh
okctx setup --yes --embedding gemma --threads 2 --decision off
okctx search "check a rollout" --scope project --mode hybrid --rrf --rerank --explain
```

## Compare fairly

Embeddings represent title and description. Keep queries and scope fixed, compare the first relevant rank and separate cold and warm timings. Look for `encoded` and `reused` in stderr. Hybrid normally blends scores. RRF combines ranks with k=60. Reranking uses title and tag rules on up to 32 candidates. A second model can increase latency. To return to keyword defaults, run `okctx setup --yes --embedding off --decision off`. Downloaded files remain.

## Hierarchical vector retrieval

For scopes of at least 512 documents, HNSW selects up to the larger of 64 and eight times the result limit per model. When this reaches half the scope, the CLI scores every vector. Candidate selection uses an 8-bit graph. Final scores use original 32-bit vectors. Hybrid mode adds top BM25 candidates and two-model retrieval takes the union of both graphs.

Building the graph costs time on the first run. Subsequent queries replace changed entries. A forced refresh or more than 25% membership churn (insertions plus removals relative to the current count) rebuilds the graph. If the graph is unavailable, the CLI falls back to an exact scan. Approximate search can miss relevant items. Compare with --exact on the same query.

```sh
okctx search deploy --mode hybrid --limit 8 --explain
okctx search deploy --mode hybrid --limit 8 --explain --exact
okctx context deploy --mode semantic --exact --explain
```

With a model installed, pass `--exact` to `search` or `context`. If the default is BM25, also specify `--mode semantic` or `--mode hybrid`. This bypasses decision routing and title shortcuts, scores all vectors in scope and reports inference failures. It is incompatible with `--focus`. The result limit only caps output. Add `--refresh` to `context` to include the latest edits.

## Choose a local retrieval method

On main, explicit `--mode adaptive` uses BM25 for an exact title or tag match (ASCII case insensitive), hybrid for identifiers containing a hyphen, underscore, period or slash, and semantic search otherwise. If local inference fails, it warns and falls back to BM25. Add `--exact` to bypass the title shortcut, score every vector and report inference failures. Explicit mode selection bypasses remote decisions. Use `--explain` to inspect the route.

BM25 remains the default. Specifying adaptive mode opts into using installed embeddings. Configure how many bodies the agent sees separately in [context budgets](Context.md).

## Reduce initial indexing work

With local embeddings, `--mode cascade` takes the highest positive BM25 matches, up to 32 or the requested limit if larger, then ranks them by cosine. A fresh unfiltered context request reads only those metadata rows from SQLite. With no lexical overlap it returns no hits. Use semantic or hybrid for paraphrases. Adding --exact to cascade scores the whole scope by cosine.

## Bound embedding work

`--mode staged` normally embeds the top eight BM25 candidates locally. Larger limits raise the candidate count. With `--limit 1`, a unique exact title in the pool can avoid model loading. Both staged and cascade depend on lexical overlap. For paraphrases, use an installed semantic model.

`--mode remote` reranks at most 32 BM25 matches using an OpenAI-compatible embeddings endpoint. The request can include the query and each candidate's title and description. Use it only for approved inputs. Configure `OKCTX_EMBEDDING_URL`, `OKCTX_EMBEDDING_KEY` and an optional `OKCTX_EMBEDDING_MODEL` of `embeddinggemma-2` or `qwen3-embedding-0.6b`. The default alias is `embeddinggemma-2`. A separate local runtime is unnecessary. The CLI requires this mode explicitly on each invocation and rejects `--exact`, `--rrf` and `--rerank`.

Remote vectors use `remote.sqlite3` in the cache directory. Cache keys include the endpoint, model and input. Use `--refresh` after replacing a model behind an alias. `--decision off` disables routing only. See [what leaves the machine](Decision.md).

## Limit metadata sent for remote ranking

Use `--remote-candidates N` with an explicit `--mode remote` on `search` or `context`. This is a per-run bound on the number of BM25 candidate documents. The result count `--limit` must fit inside the bound. If omitted, the result count is five and the candidate bound is 32. No key is needed when every input vector is cached.

For an approved public bundle and configured embedding endpoint, try this command.

```sh
okctx context "release procedure" --scope project --mode remote --remote-candidates 15 --limit 3 --decision off --evidence auto --budget 4096 --explain
```

A new question and 15 uncached documents fit in one batch of 16. A 32-document pool may need three batches. Cache hits and duplicate inputs reduce the count. The query is separate from the candidate limit. A document outside the BM25 pool cannot reappear during vector ranking. In our 213-question Korean MIRACL test, reducing the pool to 15 cost 22 net evidence hits. Validate on your own questions before changing the default.

The local SQLite vector cache uses write-ahead logging with normal synchronization. Keep its database and sidecar files together on local storage. An interrupted host can lose recent cache entries. Recreating them can cause another embedding request. Close active streams or use the SQLite backup API to copy the cache. If your gateway serves an updated model behind an existing alias, refresh the vectors.

## Reuse local query vectors

SQLite holds up to 128 query vectors per local model. The CLI probes eight slots and checks the complete input digest. If all eight are occupied, it looks for a matching digest or a free slot within the same model’s 128 query keys. Only a full cache replaces the oldest of the eight initial choices. Hits do not update timestamps. Document vectors use separate keys.

An unseen query can still require encoding. Use `--explain` to check `encoded`, `reused` and model loading. Use `--refresh` to force recomputation. The [benchmark protocol](Benchmarks.md) separates first use from repeat queries.

## First local Qwen lookup

The Linux x86-64 source build can open the installed Qwen3-Embedding-0.6B graph using [ONNX external data](https://onnx.ai/onnx/repo-docs/ExternalData.html). During startup it keeps the graph in memory and points 197 large byte tensors at their locations in the original file. There is no converted file, persistent model server or additional download.

Check `--explain` on a query that needs the encoder. The line with `load_ms` reports `source=offsets` when this succeeds. The graph description must match the pinned model, including the referenced offsets and lengths. The [runtime option](https://github.com/microsoft/onnxruntime/blob/main/include/onnxruntime/core/session/onnxruntime_session_options_config_keys.h) supplies the local model directory. The installer verifies the full file. Install only trusted models.

Other layouts, platforms and runtimes can still use `source=file`. The ordinary loader also handles Gemma. A warm stream may instead show `session=reused`. With all vectors cached there may be no load at all. A faster load does not remove the cost of encoding missing documents.

## Keep candidates, skip redundant work

For one bundle of at least 50,000 indexed documents, a packed shortlist of up to 32 can defer broad terms. If the score bound cannot establish a small candidate set, the scorer uses the full list. A stream can also keep repeated, expensive lists in a 4 MiB encoded window scoped to the current catalog snapshot. A changed revision invalidates that reuse. This is independent of `--remote-candidates`, which changes the documents considered by the embedding model.

Measure both memory and latency. In [paired trials](https://github.com/BAEM1N/okctx/blob/main/bench/results/postings-contrasts.csv) the benefit was concentrated in the wider shortlist. Candidate order and output matched on all tested queries. New topics, cold caches and other folder layouts may behave differently.

## Repeated searches in a frozen wiki

Use `--stream --stable-index` only for an immutable snapshot. Omit `--stable-index` for a changing wiki. Measure the first lookup separately because it includes catalog validation.

- For HNSW the stream can retain at most 2 MiB of verified graph bytes and membership data per backend. A hit requires the same model stamp, scope and complete list of document IDs. IDs are mapped to the current row order on every lookup. Look for `hnsw: hit` with `source=stream` under `--explain`.
- When the scoring pool times the number of models fits 1,024 entries, a stream can reuse document vectors previously checked for width and normalization in SQLite. Vector values occupy at most 4 MiB, with additional space for the map and runtime. `vectors memory=` counts document vector hits on that request.
- These temporary copies are released with the stream. `--exact` still scores every candidate. Query vectors and decision receipts are separate disk caches. See [decision options](Decision.md) for the scope of `--decision-cache-only`.
