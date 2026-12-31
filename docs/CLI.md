# CLI and configuration

[한국어](CLI-KO.md)

## Choose a command

| Command | Purpose |
|---|---|
| `paths` · `config` | Inspect active roots and user settings. Config with flags saves changes. |
| `setup` | Choose models, CPU threads and routing. |
| `doctor` | Check sources, instructions and settings offline. Add `--check` for a nonzero exit code on warnings or errors. |
| `connect` | Preview, check, update or remove two [managed instruction lines](Agents.md). |
| `mcp` · `hint` | Serve one local tool or suggest a reference for a prompt. [Client examples](Integrations.md) |
| `init` | Preview project entry documents. Add `--write` to import missing concepts. |
| `handoff` · `session` | Draft a handoff, resume a task or check work before closing. |
| `context` | One JSON object with bounded output. |
| `find` | Find document IDs by part of a file name or path. [Details](Search.md) |
| `tree` · `search` · `grep` | Browse folders, rank metadata or find literal body text. |
| `watch` | Monitor Markdown edits in the foreground. Use `--once` to reconcile the catalog and exit, `--warm` to prepare search indexes and `--status` to inspect them. [Details](Search.md) |
| `outline` · `read` | List numbered headings or read original Markdown. |
| `template` · `capture` | Generate a skeleton or convert a Markdown note. |
| `audit` | Review references and possible duplicates. |
| `agent` · `hook` · `guide` | Load built-in project instructions, the personal hook or field definitions. |
| `decide` | Ask the configured provider for a plan. Can contact Jev by default. |
| `schema` | Print machine-readable commands and response shapes. |

```sh
okctx --help
okctx context --help
okctx agent --help
```

## Path precedence

`--project` and `--global` override their environment variables. Otherwise okctx discovers the project and checks for an `okctx.global` file beside the binary before using the personal default. Use private cache directories because metadata may persist.

| Variable | Default |
|---|---|
| `OKCTX_PROJECT` | `okf/`, `.okf/`, `docs/okf/` |
| `OKCTX_GLOBAL` | `$HOME/.okf` |
| `OKCTX_CONFIG` | `$HOME/.okctx/settings.json` |
| `OKCTX_CACHE` | `$HOME/.okctx/cache` |
| `OKCTX_MODELS` | `$HOME/.okctx/models` |

Without overrides, the CLI reads the previous ~/.config/okctx/settings.json until the new settings file exists. If the new model folder is absent, previously installed weights under ~/.cache/okctx are reused. Run okctx paths to check the active locations.

The cache/search.sqlite3 database holds per-bundle metadata, term frequencies, embeddings and HNSW graphs. Regular search detects additions, edits and deletions using file size and modification time. Use --refresh for edits that preserve both. The context command and search --cached can skip file checks for up to 60 seconds.

For repeated work see [streaming and token budgets](Context.md). Optional remote embeddings use `OKCTX_EMBEDDING_URL`, `OKCTX_EMBEDDING_KEY` and `OKCTX_EMBEDDING_MODEL`. Jev uses `LITELLM_BASE_URL` and `LITELLM_API_KEY` independently. Keep credentials outside the bundle and see [transmission rules](Decision.md).

## Check the source build

- Use `agent hook --markdown DIR` and `context --markdown DIR` to browse [existing files](Markdown.md). Add `--if-present` to the hook to skip projects without reference files.
- Bound [related documents](Context.md) with `--follow-links 1 --link-seeds 2 --link-limit 1`.
- Set `--judge-min-savings N` for [Jev evidence checks](Decision.md).
- Offer [one folder level on an empty Markdown result](Markdown.md) with `--tree-on-miss`.
- `agent hook --markdown docs --map-bytes 500` adds [sample path IDs](Markdown.md) to the second line.
- `--semantic-on-miss N` retries an empty Markdown search with local embeddings when at most N documents are in scope.
- `--remote-candidates 15` caps [remote embedding work](Search.md) at 15 documents. Requires `--mode remote`.
- `--no-model-timeout` waits for model responses. See [gateway behavior](Decision.md).
- `--decision-cache-only` reuses saved routes and gated verdicts. [Remote embeddings are independent](Decision.md).
- `--overlap-routing` can encode a new query during a live routing call in a stream. [When this uses extra CPU](Decision.md)

- Use `okctx schema` or the command’s `--help` to confirm the installed binary supports these options.
