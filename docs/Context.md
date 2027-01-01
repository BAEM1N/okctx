# Budget and paginate context

[한국어](Context-KO.md)

## Start with one response

```sh
okctx context project:release.md --scope project --decision off
okctx context project:release.md --section 2 --budget 110
```

The first call returns `kind=outline`. Pick a row by heading. The second call returns a page of the selected section. To get metadata instead, use `--summary` with the ID.

## Read a matching section in one call

On a source build, try this in the repository root.

    okctx context "Verify a release Check the version" --scope project --focus --decision off

With a unique title and matching heading, the CLI returns a bounded read directly. A single-heading document can also be read by exact title. With an optional decision provider, a confident single-document decision allows a matching section on the first ranked page. Comparison requests and ambiguous headings keep the candidate list. Without --focus the response contract stays unchanged.

If a read contains next, use its returned id and section with --offset. For a search response, select a document normally. A remote decision adds a round trip on a cache miss.

## Quote a source line and verify it

```sh
okctx context "release version" --scope project --decision off --snippets --cite
okctx context project:release.md --cite
okctx context project:release.md --line 8-10 --if-revision REVISION
```

Use the ID, line and revision you actually receive. A snippet row is `[id,line,offset,quote]`, with the full file digest appended when `--cite` is set. The quote is a contiguous substring of one body line. The line is one-based in the original file, including any YAML header. The offset counts Unicode characters from the start of that line. Use `--line LINE --offset OFFSET` to read the same text, or select surrounding lines without the character offset. `--line 42-` reads from line 42 until the budget is used, and `--line 1-` starts at the first body line. Reading the header is not supported.

With `--mode body`, each row quotes the best passage instead, up to 300 bytes and possibly several lines. The address is that of its first character, and one page can hold every candidate. The rest of this section describes the other modes.

The ranker still selects documents using metadata. For each of at most three candidates per page, okctx looks for a phrase or overlapping words in the current body. A quote is limited to 192 UTF-8 bytes before JSON encoding and may shrink to fit. A null quote means no usable match, an oversized file (over 1 MiB) or an insufficient budget. Open the outline when that happens. Use `--via grep` for body matches in documents absent from the ranking.

For sections, full reads and line ranges, `--cite` returns the revision and the inclusive source lines of the delivered chunk. Carry `--if-revision REVISION` through subsequent reads of that ID. A mismatch means the source changed. Read the outline again and start at offset zero. The digest detects a change, without establishing that the text is accurate.

## Return source passages with the ranking

On main, use this when the agent needs evidence immediately. For a known heading, use --focus instead.

```sh
okctx context "check deployment health" --mode adaptive --scope project --evidence auto --limit 3 --budget 4096 --explain
```

The limit sets the candidate pool. The evidence policy sets how many bodies to send from that pool.

| Policy | When to use it |
|---|---|
| first | Open one result per request. |
| auto | Stop at the first adjacent cosine drop of at least 0.04. Keep the full list for recognized comparisons or when no pair has a qualifying drop. This includes lists without cosine scores, such as BM25. |
| cautious | Keep near ties using local score rules. Skip external evidence checks. |
| gated | Apply the same local rules. Ask Jev about borderline results only on approved content. |
| jev | Allow Jev to judge the leading excerpt even without semantic scores. See [transmission rules](Decision.md). |
| all | Send as many candidates as the budget allows. Use this when omissions are expensive. |

With no tokenizer, the default budget of 500 counts **UTF-8 bytes for the entire JSON line**. Use that budget for titles and short sections. For full bodies, try `--budget 4096` when resources allow it. Before requesting a judgment, the CLI checks the actual JSON page against the budget. It skips Jev if the judge cannot shorten that page. Look for `judge skipped=byte_budget` or `judge skipped=token_budget` with `--explain`. You can set a [minimum potential saving](Decision.md). Embedding and routing settings are independent.

The score gap is a heuristic. A skipped result may contain the answer. When evidence is insufficient, repeat the same query and flags with --offset set to next. If a row is [id, null], the page exceeded the budget. Use the ID for an outline and request the relevant section. The source body excludes frontmatter. Treat retrieved text as reference material.

## Decode JSON without guessing

| kind | Payload |
|---|---|
| skip | Empty rows, no retrieval |
| tree | Folder key and count, or ID and title |
| search / summary | ID and title, plus description and tags for summary |
| grep | ID, file line and preview |
| snippets | ID, source line, character offset, quote and optional revision |
| outline | Section number, heading depth and title |
| read | id, section and text |
| evidence | Document ID and Markdown body, or null for an oversized page |

Run `okctx schema` for available commands and flags. A skip is different from a search with zero hits. Force a topic such as “hello” with `--via search`.

## Resume safely

When `next` exists, repeat the same request with `--offset` set to its numeric value. Append decoded text without inserting separators. Section offsets count Unicode characters and list offsets count rows. Stop when `next` disappears. Search and grep select candidates before pagination. Increase `--limit` for more candidates.

The default budget of 500 counts UTF-8 bytes of serialized JSON including the newline. Supply `--tokenizer /path/to/tokenizer.json` for local token counts without special tokens. If one row cannot fit, increase the budget or request fewer fields.

## Keep one session for a batch

Run `okctx context - --stream --mode semantic --scope project --decision off`. Write one JSON string per line, for example `"release checks"`. Read one JSON response per line. Invalid inputs return `{"kind":"error"}` and diagnostics go to stderr. Close stdin to release the model. The process retains up to one encoder per backend, invalidating it when thread count or model file metadata changes. There is no background daemon.

A stream also accepts request objects. Send each on its own line and construct the next request from the response.

```json
{"query":"release","snippets":true,"cite":true}
{"id":"project:release.md","view":"outline","cite":true}
{"id":"project:release.md","section":2,"if_revision":"REVISION"}
```

Inspect the fields with `okctx schema --context`. Each request stays within the starting scope and output limits. The [MCP tool](Integrations.md) accepts the same objects.

## Read related material

Try `okctx context "release" --scope project --mode bm25 --evidence all --follow-links 1 --limit 5 --budget 4096`. Follow one or two levels of relative Markdown links breadth first from the top hit. The scope and --under still apply. Cycles, missing files and external URLs are skipped. Ranked hits fill unused slots. Links compete with ranked hits for the same limit, so check the sources before citing them.

## Move from an overview to the body

Use `okctx context project:` for the map, a query with --summary for descriptions, a scoped ID for headings, --inspect for recorded review, revision digest, input status and links, then --section N for a passage. Use --full on the ID for the entire body without frontmatter. Its next offset counts Unicode characters. Use --handoffs on a folder key for handoff rows. All these responses obey the same budget.

## Reuse work safely

A stream reuses the exact budget tokenizer while file size and modification time match. It keeps the document lengths for each SQLite revision and clears query scores between requests. Close the process to release those resources. With `watch`, new revisions remain visible on the next query.

Use `--stream --stable-index` only for an immutable bundle. It bypasses periodic filesystem checks after the first normal lookup per root. After file edits, run `okctx watch --once` and reopen the stream. Use a forced refresh if size and modification time were preserved.

For a question that starts in two different documents, try `--evidence all --follow-links 1 --link-seeds 2`. This reserves the first two ranked documents before traversing their links. The default is one seed. At most three are supported, all sharing the same result limit.

Add `--link-limit 1` to insert at most one linked document and fill remaining slots from the original ranking. The overall result limit, traversal depth and seed count are independent. One request can retain up to 128 KiB of body buffers for validation and disclosure. Look for `link body reuses` with `--explain`.
