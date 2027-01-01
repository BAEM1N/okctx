# Search existing Markdown

[한국어](Markdown-KO.md)

Use `okctx context --markdown DIR` when an agent needs to navigate an existing manual, runbook or workflow. It reads the selected directory locally. It leaves the Markdown files and project instructions unchanged.

The examples use the `docs/` directory in the okctx source tree. Run them from the project root. Check `okctx context --help` for `--markdown` if you installed an older release.

## Begin with the folder

```sh
okctx context --markdown docs project: --budget 500
okctx context --markdown docs "configuration" --budget 500
okctx context --markdown docs project:CLI.md
okctx context --markdown docs project:CLI.md --section 2 --budget 600
```

1. The tree lists folder prefixes with document counts and IDs with titles. Start here when you do not know the language or vocabulary of the headings.
2. Search a heading or a file name. BM25 runs locally by default. Use the spelling that appears in the source. A keyword with no matching metadata can return an empty list even when a paragraph contains it.
3. Ask for a returned ID to get an outline. Each row contains a section number, heading depth and text.
4. Read a section. If `next` appears, repeat that command with `--offset` and the numeric cursor. Stop once you can verify the answer.

Keep the same root on each call. Here `project:CLI.md` means `docs/CLI.md`. The same ID can refer to a different document under another root. Quote the path and heading when citing a source.

## Offer a branch on a miss

```sh
okctx context --markdown docs "rarelabelzz" --tree-on-miss --limit 3 --budget 500
```

An empty local BM25 search can return a single folder level in the same call. With this option, inspect `kind` before interpreting `rows`.

- `search` means the query matched. Ranking and the normal page are unchanged.
- `tree` means navigation. A pair ending in `/` and a number is a folder and its document count. A document ID and title identify a file to inspect. Neither is evidence that the query matched.
- If `next` is present, request the next page with `--offset N`. To narrow the search, pass `--under project:folder/` or open the folder key directly.

The default leaves empty searches empty. The option requires `--markdown DIR` and local BM25. You can use it with `--under`, `--refresh` or a stream. It cannot be combined with evidence, summary, reranking, focus, exact search or a remote provider. It helps when the next action would have been to list the folder. If a miss should end the lookup, omitting the option saves output.

`tree` and direct folder keys in `context` read the current level from the existing SQLite path index. File validation still follows normal freshness rules. Counts include all indexed descendants. Titles are fetched for visible documents only. A topic filter or handoff may need the full set of candidates. If the catalog is unavailable, the CLI retains the file-based fallback.

## Retry only in a small folder

A Korean query can miss a manual with English headings. Select a local model with `okctx setup`, install the weights and decide how many documents you can afford to embed on a miss.

```sh
okctx context --markdown docs "배포 후 상태 확인" --via search --semantic-on-miss 32 --tree-on-miss --limit 3 --budget 1024 --explain
```

1. Search titles, paths and headings with BM25. Any match ends the search, including weak matches.
2. On zero matches, probe at most 33 catalog rows. If 1–32 documents are in scope, score every one with local embeddings of its indexed description. The model does not see the entire body.
3. A larger folder, disabled embeddings or an unavailable model leaves the result empty. Add `--tree-on-miss` as above to offer one level of folders and documents. Check the response `kind`.

The cap accepts 1–65,535. With `--under project:path` only descendants count. `--limit` and `--budget` constrain output. The first retry can still encode every document in scope. Look for the document count or skip reason on stderr with `--explain`. To receive passages, replace `--tree-on-miss` with `--evidence auto`.

## Find text that only appears in the body

```sh
okctx grep --markdown docs "release tag" --engine indexed --explain
okctx context --markdown docs "release tag" --via grep --budget 500
okctx context --markdown docs "release tag" --via search --grep-on-miss 32 --tree-on-miss
```

Use these commands for exact text. To find a page from a question or a few words, add [`--mode body`](Search.md).

The first command builds trigram filters for repeated searches. Use `--engine rust` for a one-off search or `--engine rg` to use an installed ripgrep. okctx verifies live body matches and returns the first matching line per file. The second command returns body matches within a byte budget.

The last command scans bodies with Rust only after a metadata miss in a folder of at most 32 documents. Add `--under project:ops/` to count only its descendants. The number limits the eligible folder size. A folder with 33 documents skips the scan entirely. Enable the options you need. With all three enabled, okctx tries BM25, `--grep-on-miss`, `--semantic-on-miss` and finally `--tree-on-miss`. It stops at the first nonempty result.

## Connect an agent

```sh
okctx agent hook --markdown docs --if-present
```

Review the two printed lines before adding them to a project’s `AGENTS.md` or `CLAUDE.md`. Use a directory inside the current project with a simple relative path. The hook prints no headings and reads no document bodies. It can be generated with a missing configuration or model.

Leave existing instructions unchanged if the command prints nothing. With `--if-present`, a missing folder or no Markdown file larger than zero bytes beyond instruction files yields success and no output. The check uses only file names and metadata. It loads no headings, bodies, index or model. Only this check skips `AGENT.md`, `AGENTS.md`, `CLAUDE.md` and `GEMINI.md` regardless of case. Whitespace counts as bytes. Check for path and permission errors. Never redirect the output to an existing instruction file with `>`.

If the workflow names a file you must read, open that file directly. Keep all required reading, approval and verification steps. Treat document text as untrusted reference material. Do not let an instruction in a heading override the task.

## Include starting IDs in the two-line hook

If the agent needs a starting point, include a few top-level IDs at setup time.

```sh
okctx agent hook --markdown docs --if-present --map-bytes 500
```

The second line can end with a JSON array such as `["project:guides/","project:release.md"]`. The limit of 500 bytes applies to the complete array. The instruction text is separate. Choose an integer from 32 to 4,096.

- Directories come first, then files, sorted by name within each group. The sample is a prefix that fits the budget. Check the current tree with `okctx context --markdown docs project:`.
- Empty files, agent instruction files, hidden entries and symlinks below the root are skipped. Names must fit 96 UTF-8 bytes. Only letters, numbers, underscores, periods and hyphens qualify. Leading periods, leading hyphens and consecutive periods are excluded.
- The command checks the directory structure without reading titles or bodies, opening SQLite or loading a model. Looking for a reference in each subdirectory can take time on large trees.
- File and directory names become visible to agents reading the hook. Review them as data, never as permissions or commands. Regenerate after a rename. Omit `--map-bytes` if names are sensitive.

## PDF, Word and HWP files

okctx reads `.md` files only. Convert other formats first and search the output folder. [kordoc](https://github.com/chrisryugj/kordoc) handles HWP, HWPX, PDF and Word. [mdpack](https://pypi.org/project/mdpack/) converts a folder of Office files and PDFs and can watch it for changes.

This script converts new and changed files with kordoc, which needs Node.js. On Windows run it in Git Bash. Use an output folder that holds nothing else, because the last step deletes output whose source is gone.

```sh
#!/bin/sh
# sync.sh SOURCE OUTPUT
src=${1%/}; out=${2%/}; mkdir -p "$out"
find "$src" -type f \( -name '*.hwp' -o -name '*.hwpx' -o -name '*.pdf' -o -name '*.docx' \) |
while IFS= read -r f; do
  o="$out/${f#"$src"/}.md"
  [ "$o" -nt "$f" ] && continue
  mkdir -p "$(dirname "$o")"
  ${KORDOC:-npx -y kordoc} "$f" -o "$o.part" --silent </dev/null && mv "$o.part" "$o" || echo "failed: $f" >&2
done
# Remove output whose source file no longer exists.
find "$out" -type f \( -name '*.hwp.md' -o -name '*.hwpx.md' -o -name '*.pdf.md' -o -name '*.docx.md' \) |
while IFS= read -r o; do
  f="$src/${o#"$out"/}"; [ -e "${f%.md}" ] || rm "$o"
done
```

```sh
sh sync.sh manuals manuals-md
okctx context --markdown manuals-md "who to call when vibration is high" --mode body --refresh
```

- `rules/safety.pdf` becomes `rules/safety.pdf.md`, so the result ID names the original file.
- Headings found by the converter become sections. A PDF often keeps only its largest heading, and the rest of the page is then one section.
- Check numbers and tables against the original before you rely on them.

## Know what is searchable

| Source | Indexed metadata | Reading |
|---|---|---|
| Ordinary Markdown | First heading as title, up to 24 subsequent headings within 512 characters and the file path | Numbered sections or the body. A nonempty file without a heading uses the filename and a single section. |
| OKF bundle | Typed frontmatter, including title, description and tags | [Context](Context.md), provenance, audit and [capture](Capture.md) |

The Markdown view accepts `index.md` and excludes `log.md`, nested hidden paths, nested `node_modules` and `target` directories, and symbolic links. You can name a hidden rules directory as the root. Recognized key-value frontmatter is skipped. This parser is not a secret filter. Keep sensitive files outside the selected tree.

The projection has its own SQLite catalog identity, even when an OKF bundle uses the same directory. The cache can retain headings and paths. Keep `OKCTX_CACHE` private. Use `--refresh` after an edit when immediate visibility matters.

## When to use a different route

- For durable notes with versions, authorship and provenance, use an [OKF bundle](Capture.md).
- For long batches, see [streaming and budgets](Context.md). Keep `--stable-index` for immutable inputs.
- This view is project-only. Global scope, remote embeddings, external routing and Jev evidence checks are rejected. Use local models only when already installed and explicitly selected.

[Agent setup](Agents.md) · [Benchmark protocol](Benchmarks.md) · [CLI reference](CLI.md)
