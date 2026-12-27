# Audit links and troubleshoot a bundle

[한국어](Audit-KO.md)

## Review one document at a time

```sh
okctx audit --id project:release.md --days 180
okctx audit --days 180
```

The ID filter narrows output. Building backlinks still reads the project bundle. Audit defaults to project scope. Relative Markdown links and source references produce links, backlinks and missing targets. External URLs are not fetched. The reserved bundle files index.md and log.md are outside the concept graph.

## Triage findings

Review stale notes against the original source. Age uses the latest recorded change or creation date. Future and undated entries need a provenance check. Matching titles or whitespace-normalized bodies are review candidates. Check applicability and incoming links before merging anything. Audit never edits documents.

## Diagnose an empty result

1. Check `okctx paths` and `okctx config`. Keep the same project path on every call.
2. Confirm a UTF-8 Markdown file begins with YAML delimited by three dashes and a nonempty string type. Hidden entries are skipped.
3. Run `okctx tree project: --refresh`. A cached index can be reused for up to 60 seconds.
4. Try `okctx grep "build ID" --scope project --explain`. A body match can exist even when metadata search misses.
5. For runtime failures use `--mode bm25` and verify the runtime beside the executable before enabling embeddings again.

## Input changes

The inputs field compares tracked project files with the saved digest. Results are unchanged, changed or unavailable. needs_review also flags age, missing links and direct references to a flagged concept. See review_links for these dependencies. verification_recorded only reports a reviewer and date on file. Use `okctx session finish` for a bounded project review queue. It never edits notes.
