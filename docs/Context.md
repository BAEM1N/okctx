# Budget and paginate context

[한국어](Context-KO.md)

## Start with one response

```sh
okctx context project:release.md --scope project --decision off
okctx context project:release.md --section 2 --budget 110
```

The first call returns `kind=outline`. Pick a row by heading. The second call returns a page of the selected section. To get metadata instead, use `--summary` with the ID.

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
