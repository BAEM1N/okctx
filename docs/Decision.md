# Control Decision routing and privacy

[한국어](Decision-KO.md)

Routing and gated verdicts share a one-hour SQLite cache of up to 1,024 entries. Keys include the endpoint, model and request digest. A gated entry stores the stop decision and its confidence. The cache omits the original excerpt. Use `--refresh` to bypass a saved decision.

## Use saved decisions only

After a live run on approved public data, keep the same `LITELLM_BASE_URL` to identify its cache. Replay does not require an API key. This example sends no routing request.

```sh
okctx context "release checks" --via search --scope project --decision jev --decision-cache-only --limit 3 --explain
```

- The flag lasts for one process. Reuse requires the same endpoint, model and request within one hour. `--refresh` bypasses reuse. Missing or expired entries leave the default search route in place. Look for `cache` or `cache_miss` under `--explain`.
- Applies to Jev, Gemini and OpenAI routing. With `--evidence gated`, a missing verdict keeps the local safeguards. The CLI rejects `--evidence jev` in this mode.
- This switch controls decisions only. `--mode remote` and configured remote embeddings operate independently. For local work, choose a local retrieval mode and check embedding settings. Plain Markdown directories allow local retrieval only.

## Run routing and a warm encoder together

For an approved stream of new questions that usually need semantic or hybrid retrieval, try `--overlap-routing`. First select **one local embedding model** in setup. Leave the per-query `--mode` flag unset so the router can choose. This example contacts Jev. It assumes a trusted gateway, credentials and a configured local model.

```sh
printf '%s\n' '"How do I validate a release?"' '"Which logs show a stalled migration?"' |
  okctx context - --stream --scope project --via search --decision jev --overlap-routing --limit 3 --explain
```

- A live route runs on one short-lived HTTP worker. The stream thread may encode the question using an existing session. It never loads a model for speculative work. The first question can load one through the ordinary ranker.
- Local shortcuts and saved decisions bypass speculative work. A vector cache hit also skips encoding. The configured fallback must be adaptive, semantic or hybrid. Choosing both encoders, disabling embeddings or routing, or using a fixed search method leaves no opportunity to overlap.
- If a live decision selects BM25, the CLI discards the speculative vector. It never writes that vector to SQLite. This can waste CPU and delay a fast keyword query. Keep the default serial behavior for mixed, literal-heavy or resource-constrained workloads.
- With `--explain`, `overlap=used` or `overlap=discarded` and `query_ms` describe a speculative encode. The route's `elapsed_ms` covers both concurrent operations. Measure end-to-end latency directly. The ranker still reports the new vector in `encoded` when it consumes it.
- This switch is specific to a routed context stream. It cannot be paired with `--mode`, `--markdown`, `--refresh` or `--decision-cache-only`. It does not overlap the separate evidence judgment.

## Decide whether to send a query

Use `okctx context deploy --scope project --decision off` for private work. The local router recognizes scoped IDs, simple greetings, common filenames and list requests. Exact title or tag matches can also bypass the provider. An explicit search mode skips remote classification.

## Decide when to stop reading

Only for material approved for transmission, use `okctx context "release checks" --scope project --mode bm25 --decision off --evidence jev --limit 3 --budget 4096`. **This explicitly sends your query and up to 1,200 characters of the leading Markdown body**, even with routing off. Jev uses the configured gateway and the jev-latest alias. A yes probability of at least 0.85 stops after one document. Use next to continue. Comparisons and lists of at most one hit skip this call. The CLI also skips the call when the [byte budget](Context.md) rules out even an empty row for the next passage. Exact-token budgets skip this optimization. A missing key, invalid verdict or four-second timeout keeps the remaining candidates subject to the output budget. Prefer --evidence auto for local work.

Jev routes single file literals and codes such as Cargo.lock and E0425 locally. For other queries it distinguishes a literal lookup, a general concept and a relation involving a named entity. A single fact can still need hybrid search. Inspect --explain for the source and confidence. Do not use the confidence as a correctness guarantee.

## Test a trusted gateway

Set `LITELLM_BASE_URL` and `LITELLM_API_KEY` through your secret manager. Use a trusted HTTPS endpoint. Only run the following with an approved public test phrase. The gateway receives the query and classification prompts and can log or forward them. Routing receives no document content unless you put it in the query. The separate evidence judge below sends a passage.

```sh
okctx decide "git merge" --decision jev
okctx context "release checks" --scope project --decision jev --explain
```

Jev uses `/v1/systemone`. The openai, gemini and custom adapters require a LiteLLM-compatible `/v1/decisions` endpoint. Set `--decision-model` to a registered alias. The standalone decide command can default to Jev when no provider is configured.

## Wait for a model to finish

Add the global flag `--no-model-timeout` to an existing trusted invocation, or set `OKCTX_NO_MODEL_TIMEOUT=1` for that process. This removes the CLI deadline for routing, evidence checks and remote embedding. The flag leaves network features off unless you enable them separately. It does not change saved settings. A silent service may require manual cancellation. Gateway errors, response size limits and input checks still apply.

One process can reuse a connection across queries and embedding batches. It retains at most two idle connections, one per host. Each request carries its own credentials. Local searches never initialize the HTTP client.

## Interpret the trace

Inspect `source` for live, cache, fallback or off. The default timeout is 2500 ms. Below 0.75 confidence the configured search mode remains in effect. A confident single-document decision can lower the default limit from five to three. Explicit limits win. Classification time excludes retrieval and embedding.

## Limit evidence with a conditional judge

For approved material, combine a local model with the judge by running `okctx context "release checks" --mode staged --scope project --decision off --evidence gated --limit 3 --budget 4096`. Query routing and evidence selection are independent. The latter may send the query and up to 1,200 characters of the first passage to Jev. To keep the whole process local, choose `--mode bm25` or an installed local model, `--decision off` and `--evidence auto`.

The local `--evidence cautious` policy follows the same score gaps and keeps the fallback count without consulting Jev. Use it as a control to measure the judge’s contribution. With `--mode remote`, the embedding request still leaves the device.

- With descending cosine scores, a lead of 0.06 or more keeps the first passage. A lead from 0.04 to below 0.06 requires an affirmative verdict at or above 0.95 to keep just one.
- A lead below 0.04 protects the runner-up. A second gap of at least 0.04 keeps two. A second gap from 0.02 to below 0.04 can also stop at two if the first-to-third gap is at least 0.03 and Jev agrees at or above 0.95.
- When the first gap is between 0.04 inclusive and 0.06 exclusive, the fallback keeps two if the next gap is at least 0.04. Otherwise it keeps the whole shortlist. A failure keeps the local fallback. Recognized comparisons, link traversal and results without ordered cosine scores bypass the gated judge. Use `--evidence all` whenever all sources are required.
- `--explain` reports the local count, the possible shorter count and verdict reuse. `--offset` resumes at the returned `next`. Two close scores do not guarantee two full texts will fit the output budget.

The thresholds are heuristics evaluated on Korean development data. Compare [the measured policies](https://github.com/BAEM1N/okctx/blob/main/bench/FOLLOWUP.md) on your workload before enabling an external step.

## Require a useful reduction before requesting a judgment

With `--evidence gated` or `--evidence jev`, okctx compares the two possible JSON pages before a call. It accounts for escaping, the `next` cursor and trailing newline. By default a judgment must be able to save at least one unit. Increase the threshold with `--judge-min-savings N`.

```sh
okctx context "release checks" --scope project --mode staged --decision off --evidence gated --limit 3 --budget 4096 --judge-min-savings 2048 --explain
```

This example reranks with an installed local model. It asks Jev only when the local rule calls for a judgment and a positive verdict could save at least 2,048 bytes. Use only approved content. With `--tokenizer`, both the budget and minimum use tokens from that tokenizer. Choose a threshold in the new units.

`judge skipped=min_savings` keeps the local result. The reported `potential` is a possible reduction. The actual saving depends on the verdict. When there are fewer calls the generator may read more, so compare [tokens and time](Benchmarks.md) together.

## What would a judgment have to save?

Compare `gated` to `cautious` to keep the ranking rule fixed. Compare with `auto` separately because that also changes the local rule. Divide the reduction in generation cost by the number of judgments. If the mean fee exceeds that value, adding judgments increases total cost at the measured rates.

For two cached-query policies over the same 460 questions, answer generation used 45,933 fewer tokens in total. The two policies together spent $0.003731 on 118 judgments to save an estimated $0.001378 in generation. The estimated combined cost rose by $0.002353. Use [your own rates](https://github.com/BAEM1N/okctx/blob/main/bench/REPRODUCE.md) to evaluate this trade-off.
