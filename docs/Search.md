# Tune local retrieval and CPU embeddings

[한국어](Search-KO.md)

## Choose what to search

BM25 scores title, tags, path, type and description. Hangul words also produce overlapping syllable pairs. To find an exact phrase inside the body, use grep. It returns the first matching line per document and can use ripgrep.

```sh
okctx search deploy --scope project --mode bm25 --compact
okctx grep "build ID" --scope project --explain
```

## Add semantic search

The CPU runtime and a model are required. Setup persists user preferences and downloads missing weights. Start with two threads. EmbeddingGemma 2 takes about 346 MB to download, Qwen3-Embedding-0.6B about 625 MB. Choosing `both` runs them sequentially and averages cosine similarities. These file sizes do not predict peak memory.

```sh
okctx setup --yes --embedding gemma --threads 2 --decision off
okctx search "check a rollout" --scope project --mode hybrid --rrf --rerank --explain
```

## Compare fairly

Embeddings represent title and description. Keep queries and scope fixed, compare the first relevant rank and separate cold and warm timings. Look for `encoded` and `reused` in stderr. Hybrid normally blends scores. RRF combines ranks with k=60. Reranking uses title and tag rules on up to 32 candidates. A second model can increase latency. To return to keyword defaults, run `okctx setup --yes --embedding off --decision off`. Downloaded files remain.
