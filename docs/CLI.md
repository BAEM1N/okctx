# CLI and configuration

[한국어](CLI-KO.md)

## Choose a command

| Command | Purpose |
|---|---|
| `paths` · `config` | Inspect active roots and user settings. Config with flags saves changes. |
| `setup` | Choose models, CPU threads and routing. |
| `context` | One JSON object with bounded output. |
| `tree` · `search` · `grep` | Browse folders, rank metadata or find literal body text. |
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

For 256 or more documents in scope, cache/search.sqlite3 stores BM25 postings keyed by ordered search metadata. The same database caches embeddings per model. Rust computes exact dot products. Use --refresh to pick up Markdown edits immediately.
