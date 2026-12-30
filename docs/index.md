# What is okctx?

[한국어](index-KO.md)

**okctx is a Rust command-line tool that gives coding agents a small, verifiable slice of your Markdown knowledge base.** It searches a project folder and an optional personal collection. The default search works locally without a model, API key or background service.

[Install okctx](Start.md) · [Connect an agent](Agents.md) · [CLI reference](CLI.md)

## How a question becomes evidence

Already have manuals? Start with [ordinary Markdown](Markdown.md). Use the [benchmark guide](Benchmarks.md) to evaluate an integration.

Imagine a release checklist with dozens of procedures. Your agent needs to know which build to check. Returning the entire checklist wastes context and can mix unrelated instructions into the answer.

1. **Find a document.** Search titles, tags and descriptions. Get a short list of IDs.
2. **Choose a section.** Ask for the headings of one document.
3. **Verify the answer.** Read only the relevant section and cite its source.

After installation, try the sample from the root of the source tree or extracted Windows ZIP.

```console
$ okctx context deploy --scope project --mode bm25
{"kind":"search","rows":[["project:release.md","Verify a release"]]}

$ okctx context project:release.md
{"kind":"outline","rows":[[1,1,"Verify a release"],[2,2,"Check the version"],[3,2,"Check service health"]]}

$ okctx read project:release.md 2
## Check the version

Compare the running build ID with the release tag. If they differ, pause the rollout.
```

If you already know the ID and section, start at the last command. To cap the response, use [context with a budget](Context.md).

## Where the knowledge lives

Your project owns its documents. Each concept is a Markdown file with a YAML header following the Open Knowledge Format v0.3 conventions. File paths provide IDs. A change to the path changes the ID. An index can be rebuilt from the files.

```text
my-project/
├── AGENTS.md
└── okf/
    ├── release.md          project:release.md
    └── ops/
        └── restore.md      project:ops/restore.md
```

Personal notes under `$HOME/.okf` use the `global:` prefix. For private project data, use `--scope project --decision off`. Omit `--mode remote`, `--evidence jev` and `--evidence gated`.

## Choose a workflow

| Goal | Guide |
|---|---|
| Adopt okctx in an existing repository | [Installation](Start.md) and [agent setup](Agents.md) |
| Add an MCP tool or prompt-time suggestions | [Connect Codex and Claude Code](Integrations.md) |
| Turn a verified fix into a reusable procedure | [Write and revise documents](Capture.md) |
| Improve matches for paraphrases | [Search and CPU models](Search.md) |
| Understand what leaves your machine | [Decision routing](Decision.md) |
| Resolve uncertainty or missing results | [Source checks](Evidence.md) and [troubleshooting](Audit.md) |

## Common questions

### Can okctx work offline?

Yes. Once installed, BM25, literal search, section reads and built-in agent instructions run locally. Embedding setup needs the model files. `--decision off` disables query routing only. `--mode remote` may send the query, titles and descriptions. Either `--evidence jev` or `--evidence gated` can send the query and up to 1,200 characters of the first passage.

### Does a 500-unit budget mean 500 tokens?

The default counts UTF-8 bytes of the JSON response. To count tokens with a specific tokenizer, pass its local `tokenizer.json` file with `--tokenizer`. See [context budgets](Context.md).

### Can I keep personal notes out of a team session?

Use `okctx agent hook` to print the project-only instructions. For private project data, use `--scope project --decision off`. Omit `--mode remote`, `--evidence jev` and `--evidence gated`.
