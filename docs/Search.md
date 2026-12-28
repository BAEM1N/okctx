# Tune local retrieval and CPU embeddings

[한국어](Search-KO.md)

## Choose what to search

BM25 scores title, tags, path, type and description. Hangul words also produce overlapping syllable pairs. To find an exact phrase inside the body, use grep. It returns the first matching line per document and can use ripgrep.

```sh
okctx search deploy --scope project --mode bm25 --compact
okctx grep "build ID" --scope project --explain
```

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
