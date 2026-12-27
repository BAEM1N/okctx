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

## Decode JSON without guessing

| kind | Payload |
|---|---|
| skip | Empty rows, no retrieval |
| tree | Folder key and count, or ID and title |
| search / summary | ID and title, plus description and tags for summary |
| grep | ID, file line and preview |
| outline | Section number, heading depth and title |
| read | id, section and text |

Run `okctx schema` for available commands and flags. A skip is different from a search with zero hits. Force a topic such as “hello” with `--via search`.

## Resume safely

When `next` exists, repeat the same request with `--offset` set to its numeric value. Append decoded text without inserting separators. Section offsets count Unicode characters and list offsets count rows. Stop when `next` disappears. Search and grep select candidates before pagination. Increase `--limit` for more candidates.

The default budget of 500 counts UTF-8 bytes of serialized JSON including the newline. Supply `--tokenizer /path/to/tokenizer.json` for local token counts without special tokens. If one row cannot fit, increase the budget or request fewer fields.
