# Control Decision routing and privacy

[한국어](Decision-KO.md)

## Decide whether to send a query

Use `okctx context deploy --scope project --decision off` for private work. The local router recognizes scoped IDs, simple greetings, common filenames and list requests. Exact title or tag matches can also bypass the provider. An explicit search mode skips remote classification.

## Test a trusted gateway

Set `LITELLM_BASE_URL` and `LITELLM_API_KEY` through your secret manager. Use a trusted HTTPS endpoint. Only run the following with an approved public test phrase. The gateway receives the query and classification prompts and can log or forward them. Document text stays local unless you put it into the query.

```sh
okctx decide "git merge" --decision jev
okctx context "release checks" --scope project --decision jev --explain
```

Jev uses `/v1/systemone`. The openai, gemini and custom adapters require a LiteLLM-compatible `/v1/decisions` endpoint. Set `--decision-model` to a registered alias. The standalone decide command can default to Jev when no provider is configured.

## Interpret the trace

Inspect `source` for live, cache, fallback or off. The default timeout is 2500 ms. Below 0.75 confidence the configured search mode remains in effect. A confident single-document decision can lower the default limit from five to three. Explicit limits win. Classification time excludes retrieval and embedding.
