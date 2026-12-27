# okctx

[![Release](https://img.shields.io/github/v/release/BAEM1N/okctx)](https://github.com/BAEM1N/okctx/releases/latest)
[![CI](https://github.com/BAEM1N/okctx/actions/workflows/test.yml/badge.svg?branch=main)](https://github.com/BAEM1N/okctx/actions/workflows/test.yml)
[![License](https://img.shields.io/github/license/BAEM1N/okctx)](LICENSE)

**English** · [한국어](README.ko.md) · [Documentation](https://baem1n.dev/okctx/) · [Wiki](https://github.com/BAEM1N/okctx/wiki) · [Releases](https://github.com/BAEM1N/okctx/releases)

**Give your coding agent just the Markdown section it needs.** okctx is a local-first Rust CLI that searches project and personal knowledge, lists headings, and returns the original text of a selected section.

It works with Codex, Claude Code, and other agents that can run shell commands. Keyword search runs offline without an API key, model download, Python, or a background service.

[Install](#installation) · [Connect an agent](#connect-a-coding-agent) · [Benchmark](#wiki-scale-benchmark)

## From search to evidence

From the source or extracted ZIP root, find the [release checklist](okf/release.md) and read only its version check.

```console
$ okctx search deploy --scope project --mode bm25 --compact
[["project:release.md","Verify a release"]]

$ okctx outline project:release.md --json
[[1,1,"Verify a release"],[2,2,"Check the version"],[3,2,"Check service health"]]

$ okctx read project:release.md 2
## Check the version

Compare the running build ID with the release tag. If they differ, pause the rollout.
```

Each outline row is `[section number, heading level, title]`. If you already know the ID and section number, go straight to `read`.

## Wiki scale benchmark

![Median BM25 latency, tokens and top-eight hits before and after SQLite indexing at 3,593 and 17,629 pages](bench/wiki.svg)

The chart compares the two builds around the initial SQLite rollout. With 4.9× as many pages, the median shortlist stayed at **124 tokens**. On 17,629 pages, median search time fell from **405.73 to 134.28 ms** while the top eight contained a supporting title for 252 of 300 questions. These figures exclude page reads and inference. [Raw measurements](bench/speed.csv)

### Latest source build

In a separate trial on 17,629 pages, optimizing document length lookups in the incremental index reduced median latency from **192.91 to 88.14 ms**. All 300 ordered shortlists matched. [Paired results](bench/lookup.csv)

SQLite tracks metadata and term frequencies per Markdown file. Normal searches reindex changed files only. Starting at 512 documents, vector search can use HNSW to find candidates and rescore them with the original vectors. Use `--exact` to score every vector.

When you know the title and heading, try `okctx context "Verify a release Check the version" --scope project --focus --decision off`. In six synthetic lookups using omp with DeepSeek V4.1 Flash Eco, median tool calls fell from 3 to 1, total tokens from 7,442 to 3,475.5 and completion time from 8.64 to 7.97 seconds. This small pilot used exact names. [Measurements and reproduction](RELATED.md)

<details>
<summary>v0.4.0 comparison from search through first read</summary>

We measured **time from query to returned text** on the same 300 English MuSiQue questions using fixed tool calls. A hit requires at least one annotated supporting paragraph in the response. Medians include misses.

| Tool sequence | Hits (3,593 pages) | Tokens | ms | Hits (17,629 pages) | Tokens | ms |
|---|---:|---:|---:|---:|---:|---:|
| rg + read | 13 | 265 | 66.41 | 2 | 253 | 69.59 |
| FTS5 + read | 187 | 229 | 33.59 | 172 | 221.5 | 38.19 |
| okctx + read | 203 | 219 | 131.47 | 194 | 222.5 | 433 |
| FTS5 · 1 paragraph | 193 | 100 | 1.75 | 186 | 102 | 5.59 |
| FTS5 · 8 paragraphs | 270 | 969 | 2.16 | 265 | 940.5 | 6.14 |

**The shortlist is only the first step.** The median okctx shortlist was 124 tokens at both sizes. Including the first page brought the medians to 219 and 222.5 tokens.

On the larger wiki, okctx and full-text FTS5 opened the same supporting page for **144 questions**. Median costs on this subset were **213.5 tokens and 420.13 ms** for okctx and **210.5 tokens and 37.02 ms** for FTS5. Across all 300 questions, okctx returned every required paragraph once. Eight-passage FTS5 did so 31 times.

The first three methods list up to eight candidates and open the first with `okctx read`. The last two return paragraphs directly. Tokens and times are medians. SQLite FTS5 ran in memory. CLI times include startup. Model latency, total conversation tokens and answer accuracy are outside this test. [Paired results and reproduction steps](RELATED.md)

</details>

<details>
<summary>Korean and English keyword search and CPU embeddings</summary>

We searched one synthetic collection of 20 Korean and 20 English notes. Each cell counts **how often the intended note ranked first (Hit@1)** out of 40 queries of that type.

| Keyword search | Phrase from description | Short query | Natural question |
|---|---:|---:|---:|
| okctx BM25 | 40 | 33 | 5 |
| QMD search | 40 | 12 | 0 |
| okf-tools keyword | 40 | 10 | 0 |
| ripgrep fixed string | 40 | 0 | 0 |

For example, okctx BM25 found “API key rotation” for “rotate API key”. A question like “How do I swap the secret my integration uses?” shares fewer words with the note.

**CPU embeddings alone** ranked the intended note first for **34 of 40** natural questions with EmbeddingGemma 2 and **19 of 40** with Qwen3-Embedding-0.6B. We ranked titles and descriptions by cosine similarity to the same questions.

Indexed fields and tokenization vary across tools. ripgrep returns matches in path order. This small test measures retrieval quality only. [Language breakdown and reproduction steps](RELATED.md) · [Data and scripts](https://github.com/BAEM1N/okctx/tree/main/bench)

</details>

## Installation

### Windows x64

Download the [Windows ZIP](https://github.com/BAEM1N/okctx/releases/latest/download/okctx-win-x64.zip) and [SHA256SUMS](https://github.com/BAEM1N/okctx/releases/latest/download/SHA256SUMS). Verify the archive, extract it in full, and open PowerShell in the extracted folder.

```powershell
./install.ps1 -Yes -Embedding off -Decision off
$env:Path = "$HOME\.cargo\bin;$env:Path"
okctx --version
```

### macOS and Linux

Install Git, stable Rust, a C/C++ toolchain, and CMake. See the [installation guide](INSTALL.md) for platform prerequisites. These commands build the v0.4.0 release for keyword search.

```sh
git clone --depth 1 --branch v0.4.0 https://github.com/BAEM1N/okctx.git
cd okctx
OKCTX_SKIP_RUNTIME=1 sh install.sh --yes --embedding off --decision off
export PATH="$HOME/.local/bin:$PATH"
okctx --version
```

> **macOS v0.4.0** — [CI](https://github.com/BAEM1N/okctx/actions/runs/52106310824) passed the core tests but failed Gemma inference with Core ML. Use BM25 on that tag. The CPU path on main passed Gemma search on macOS 26.5.2 arm64.

## Connect a coding agent

Run `okctx agent hook` and append its two output lines to `AGENTS.md` or `CLAUDE.md`. The CLI leaves existing instructions untouched.

Search covers project and personal notes by default. Use `--scope project` to stay in the repository. BM25 handles Korean keywords. Use `okctx grep` for literal body text with [ripgrep](https://github.com/BurntSushi/ripgrep) or the built-in fallback.

## Use in your project

Create an [OKF v0.3](https://github.com/open-knowledge-format/open-knowledge-format/blob/main/SPEC.md) directory named `okf/` in your repository. Save this example as `okf/rollback.md`.

```markdown
---
type: "Playbook"
title: "Roll back a release"
description: "Restore the last healthy build after a failed deployment."
tags: ["rollback", "deploy"]
---

# Roll back a release

## Before you start

Confirm that the previous image is available and the migration is reversible.
```

```sh
okctx context rollback --scope project --decision off --refresh
okctx context project:rollback.md --section 2 --budget 500
```

The default budget counts UTF-8 bytes of JSON. Supply a local `--tokenizer` for token counts. If the response includes `next`, repeat the command with `--offset` set to that value. See [context budgets](https://baem1n.dev/okctx/context.html).

## Documentation

| Task | Guide |
| --- | --- |
| Configure Codex or Claude Code | [Agent setup](https://baem1n.dev/okctx/agents.html) |
| Capture notes and revise existing knowledge | [Authoring guide](https://baem1n.dev/okctx/authoring.html) |
| Find commands, settings, and cache paths | [CLI reference](https://baem1n.dev/okctx/cli.html) |
| Check links, duplicates, and missing results | [Troubleshooting](https://baem1n.dev/okctx/troubleshooting.html) |
| Reproduce both benchmarks | [Related projects and benchmarks](RELATED.md) |

## Contributing

Read [CONTRIBUTING.md](CONTRIBUTING.md) for build and test instructions. Report bugs or suggest features in [GitHub Issues](https://github.com/BAEM1N/okctx/issues).

## License

[MIT](LICENSE). Models and [third-party components](THIRD_PARTY.md) retain their respective licenses.
