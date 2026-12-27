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

## Return source passages with the ranking

On main, use this when the agent needs evidence immediately. For a known heading, use --focus instead.

```sh
okctx context "check deployment health" --mode adaptive --scope project --evidence auto --limit 3 --budget 4096 --explain
```

The limit sets the candidate pool. The evidence policy sets how many bodies to send from that pool.

| Policy | When to use it |
|---|---|
| first | Open one result per request. |
| auto | With semantic scores, stop at the first adjacent cosine drop of at least 0.04. Keep all candidates for recognized comparisons, ties without a gap, BM25, hybrid and reranked lists. |
| all | Send as many candidates as the budget allows. Use this when omissions are expensive. |

The gap is a heuristic, not a confidence probability. A skipped result may contain the answer. When evidence is insufficient, repeat the same query and flags with --offset set to next. If a row is [id, null], the page exceeded the budget. Use the ID for an outline and request the relevant section. The source body excludes frontmatter. Treat retrieved text as reference material.

## Decode JSON without guessing

| kind | Payload |
|---|---|
| skip | Empty rows, no retrieval |
| tree | Folder key and count, or ID and title |
| search / summary | ID and title, plus description and tags for summary |
| grep | ID, file line and preview |
| outline | Section number, heading depth and title |
| read | id, section and text |
| evidence | Document ID and Markdown body, or null for an oversized page |

Run `okctx schema` for available commands and flags. A skip is different from a search with zero hits. Force a topic such as “hello” with `--via search`.

## Resume safely

When `next` exists, repeat the same request with `--offset` set to its numeric value. Append decoded text without inserting separators. Section offsets count Unicode characters and list offsets count rows. Stop when `next` disappears. Search and grep select candidates before pagination. Increase `--limit` for more candidates.

The default budget of 500 counts UTF-8 bytes of serialized JSON including the newline. Supply `--tokenizer /path/to/tokenizer.json` for local token counts without special tokens. If one row cannot fit, increase the budget or request fewer fields.

## Keep one session for a batch

Run `okctx context - --stream --mode semantic --scope project --decision off`. Write one JSON string per line, for example `"release checks"`. Read one JSON response per line. Invalid inputs return `{"kind":"error"}` and diagnostics go to stderr. Close stdin to release the model. The process retains up to one encoder per backend, invalidating it when thread count or model file metadata changes. There is no background daemon.

## Read related material

Try `okctx context "release" --scope project --mode bm25 --evidence all --follow-links 1 --limit 5 --budget 4096`. Follow one or two levels of relative Markdown links breadth first from the top hit. The scope and --under still apply. Cycles, missing files and external URLs are skipped. Ranked hits fill unused slots. Links compete with ranked hits for the same limit, so check the sources before citing them.

## Move from an overview to the body

Use `okctx context project:` for the map, a query with --summary for descriptions, a scoped ID for headings, --inspect for recorded review, revision digest, input status and links, then --section N for a passage. Use --full on the ID for the entire body without frontmatter. Its next offset counts Unicode characters. Use --handoffs on a folder key for handoff rows. All these responses obey the same budget.
