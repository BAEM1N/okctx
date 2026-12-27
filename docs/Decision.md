# Control Decision routing and privacy

[한국어](Decision-KO.md)

The local SQLite cache keeps up to 1,024 routing decisions for one hour. Keys cover the endpoint, model, query and classification instructions. Use --refresh to bypass a saved decision. Excerpts and sufficiency decisions are excluded.

## Decide whether to send a query

Use `okctx context deploy --scope project --decision off` for private work. The local router recognizes scoped IDs, simple greetings, common filenames and list requests. Exact title or tag matches can also bypass the provider. An explicit search mode skips remote classification.

## Decide when to stop reading

Only for material approved for transmission, use `okctx context "release checks" --scope project --mode bm25 --decision off --evidence jev --limit 3 --budget 4096`. **This explicitly sends your query and up to 1,200 characters of the leading Markdown body**, even with routing off. Jev uses the configured gateway and the jev-latest alias. A yes probability of at least 0.85 stops after one document. Use next to continue. Comparisons and lists of at most one hit skip this call. A missing key, invalid verdict or four-second timeout keeps the remaining candidates subject to the output budget. Prefer --evidence auto for local work.

Jev routes single file literals and codes such as Cargo.lock and E0425 locally. For other queries it distinguishes a literal lookup, a general concept and a relation involving a named entity. A single fact can still need hybrid search. Inspect --explain for the source and confidence. Do not use the confidence as a correctness guarantee.

## Test a trusted gateway

Set `LITELLM_BASE_URL` and `LITELLM_API_KEY` through your secret manager. Use a trusted HTTPS endpoint. Only run the following with an approved public test phrase. The gateway receives the query and classification prompts and can log or forward them. Routing receives no document content unless you put it in the query. The separate evidence judge below sends a passage.

```sh
okctx decide "git merge" --decision jev
okctx context "release checks" --scope project --decision jev --explain
```

Jev uses `/v1/systemone`. The openai, gemini and custom adapters require a LiteLLM-compatible `/v1/decisions` endpoint. Set `--decision-model` to a registered alias. The standalone decide command can default to Jev when no provider is configured.

## Interpret the trace

Inspect `source` for live, cache, fallback or off. The default timeout is 2500 ms. Below 0.75 confidence the configured search mode remains in effect. A confident single-document decision can lower the default limit from five to three. Explicit limits win. Classification time excludes retrieval and embedding.
