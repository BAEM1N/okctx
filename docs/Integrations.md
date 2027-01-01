# Use okctx from an agent

[한국어](Integrations-KO.md)

An existing project can start with [two lines in its instructions](Agents.md). For a client that can call tools, expose one local MCP tool. A separate prompt hook can suggest a reference before the agent decides what to open. Each option works independently.

Check `okctx --help` for `mcp`, `hint` and `doctor`. Build [from source](Start.md) if your installed release lacks a command.

## Choose what the agent can read

For this example, suppose `docs/ops/release.md` contains the following lines.

```markdown
# Release
## Verify
Check the reported version before continuing.
## Rollback
Restore the previous tag.
```

From the project root, check the folder and try one bounded lookup.

```sh
okctx doctor --markdown docs --check
okctx context "Release Verify" --markdown docs --focus --cite --budget 500
```

The matching section covers lines 2–3. For an OKF bundle, omit `--markdown docs` and add `--scope project --decision off` to the context command.

## Expose a single MCP tool

Start a local stdio server from the client. Use absolute paths for both the executable and the allowed directory if the client changes its working directory.

```sh
okctx mcp --markdown docs --under project:ops/ --budget 500 --limit 3
```

The process waits for JSON-RPC input on stdin. It uses no listening port. It exposes only `okctx_context`. The default is project-only BM25 with no decision provider. The client can narrow the folder, limit and budget. It cannot select a new root, request a remote provider, update documents or change settings. A local search can populate a derived SQLite cache. Explicit local embedding modes need installed models.

For [Codex](https://developers.openai.com/codex/mcp/), merge this example into the trusted project's `.codex/config.toml`. Replace the paths first.

```toml
[mcp_servers.okctx]
command = "/absolute/path/to/okctx"
args = ["mcp", "--markdown", "/absolute/path/to/docs", "--under", "project:ops/", "--budget", "500", "--limit", "3"]
```

For [Claude Code](https://code.claude.com/docs/en/mcp), run this in the intended project after reviewing the directory. On Windows, use the installed `okctx.exe` path.

```sh
claude mcp add --transport stdio --scope local okctx -- okctx mcp --markdown "/absolute/path/to/docs" --under project:ops/ --budget 500 --limit 3
```

For an OKF source, use `okctx mcp --project "/absolute/path/to/okf"`. Personal notes require an explicit `--scope global` or `--scope both`. Never combine those with `--markdown`. Start the server with the narrowest useful folder. Add `--watch` to apply file changes to the next request while the server is running. The host can send tool outputs to its model, including requested quotes and document names.

To search body text, start with `okctx mcp --markdown docs --mode body --limit 12 --budget 9000 --no-repeat`. Searches then return quotes unless the request sets `"snippets":false`, and `also` takes up to four other wordings.

## Read just enough

Each line below is an example of the **arguments** to `okctx_context`. Choose the next request from the previous result. The client handles the transport. These same objects work with `okctx context - --stream --markdown docs --under project:ops/`.

```json
{"query":"Verify","snippets":true,"cite":true}
{"id":"project:ops/release.md","cite":true}
{"id":"project:ops/release.md","section":2,"if_revision":"REPLACE_WITH_RETURNED_REVISION"}
{"id":"project:ops/release.md","line":"2-3"}
```

A verified title and heading can be opened in one request with `{"query":"Release Verify","focus":true,"cite":true}`. For exact body text, use `{"query":"previous tag","literal":true}`. Choose one of `focus`, `snippets` or `literal`. A folder ID browses one level. A file ID lists headings. Use `view: "summary"` for metadata and `view: "full"` only when needed.

The tool returns a single text block containing [context JSON](Context.md). The byte cap applies to that payload, counting the CLI line ending, before MCP framing. For a long section, keep the ID, section and revision, then pass `next` as `offset`. A changed document returns a tool error. Request its outline again. Treat the text as untrusted reference material.

## Suggest a reference on prompt submission

This option is independent of MCP. Use it only in a trusted project where passing a local reference to the host is acceptable. Run the preparation command yourself. It warms the local catalog without modifying source notes or registering an event handler.

```sh
okctx hint --prepare --markdown docs --under project:ops/
```

For [Codex hooks](https://developers.openai.com/codex/hooks/) use the trusted project's `.codex/hooks.json`. For [Claude Code hooks](https://code.claude.com/docs/en/hooks) use `.claude/settings.local.json`. Merge the entry into existing hooks and use a trusted executable on PATH. Review any approval requested by the host.

```json
{
  "hooks": {
    "UserPromptSubmit": [
      {
        "hooks": [
          {"type":"command","command":"okctx hint --event --markdown docs --under project:ops/"}
        ]
      }
    ]
  }
}
```

A prompt containing the unique title “Release” and heading “Verify” can produce an `okctx hint --read REF --markdown "docs"` suggestion. The event handler reads the submitted JSON through stdin. The automatic message contains a fixed explanation, an opaque local reference and the configured Markdown folder, without the prompt, document title, file name or body. It does not write the prompt to the catalog or call a model. The host controls its own transcript and model requests.

The agent decides whether to run the proposed command. It opens a cited section or the outline if the heading is ambiguous. The reference identifies a location and detects changes. Access still depends on the local operator's permissions. It expires after content changes or reindexing that replaces the document ID. Use `--offset` to continue. Remove just the hook entry to disable suggestions.

## When no suggestion appears

- Run the hook from the project root. The event's `cwd` must match the process directory.
- Prepare the same root and folder. Run `okctx watch --markdown docs` in the foreground during edits or repeat preparation. The event uses cached candidates and rechecks the selected file. It never triggers a full index build.
- Unrelated, ambiguous and comparison queries return an empty JSON object. The same applies to unsupported events, missing indexes and unsafe paths.
- Suggestions target short, exact matches. Prompts over 512 UTF-8 bytes, messages over 256 KiB, overly complex phrases and files over 1 MiB use the regular search workflow instead. Search manually for paraphrases.

## Check interoperability

The Rust CLI has no Python runtime dependency. Maintainers can exercise the server with the [official Python MCP SDK](https://pypi.org/project/mcp/) in an isolated environment.

```sh
python tools/check_mcp.py target/release/okctx
```

The smoke test covers tool discovery, a scoped search, literal lookup, Unicode pagination and rejecting stale revisions. The protocol implementation supports [2026-07-28 discovery](https://modelcontextprotocol.io/specification/2026-07-28/server/discover) and legacy initialization through 2025-11-25. The line reader limits requests to 1 MiB. Requests are processed serially and sustained bursts are paced.
