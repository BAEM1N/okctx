# Install and configure okctx

[English README](README.md) · [한국어 설치 가이드](INSTALL.ko.md)

## Install

Run these commands from the root of an extracted source archive or a clone. For a first run, the examples below turn off both embeddings and external decisions. Run `okctx setup` later to change them.

### Windows x64

With the Windows package, extract the **entire ZIP**, open PowerShell in the extracted folder and run the following.

```powershell
./install.ps1 -Yes -Embedding off -Decision off
$env:Path = "$HOME\.cargo\bin;$env:Path"
okctx --version
```

For an interactive install use `./install.ps1` without flags. If building from source, first run `./package.ps1` in PowerShell 7 with Rust stable, Visual Studio C++ Build Tools, CMake and curl on PATH. Extract `target/okctx-win-x64.zip` and run the commands above there. The ZIP includes the CPU runtime, not model weights.

### macOS and Linux

Install stable Rust (2024 edition), a C/C++ toolchain, CMake, curl, tar and a SHA-256 utility. On macOS, install Xcode Command Line Tools. On Ubuntu, use build-essential and pkg-config. The built-in engine handles literal searches. Install ripgrep only to use `--engine rg`.

```sh
sh install.sh --yes --embedding off --decision off
export PATH="$HOME/.local/bin:$PATH"
okctx --version
```

The installer builds from Cargo.lock and downloads a checksum-pinned CPU runtime for Apple Silicon and Linux x86_64/arm64. Set `OKCTX_SKIP_RUNTIME=1` before the install command to skip it for a keyword-only install. Rerun without that setting to add the runtime later. On Intel Macs, keyword search is available and embeddings require a compatible ONNX Runtime library.

Add the bin directory to your persistent PATH if needed. The installers do not change your shell profile.

## First search

From the root of the source tree or the extracted Windows ZIP, try the bundled example.

```sh
okctx tree project:
okctx search deploy --scope project --compact
okctx outline project:release.md --json
okctx read project:release.md 2
okctx grep "build ID" --scope project
```

The compact result should be `[["project:release.md","Verify a release"]]`. The outline identifies section 2 as “Check the version”. The last command finds the same evidence by literal text and returns a line number. Omit the section number from `read` to see the full body.

## Add knowledge

Create `okf/deploy.md` under a project. Use a separate document for each independently maintained topic.

```markdown
---
type: "Playbook"
title: "Release verification"
description: "Check the health endpoint and error rate after a deployment."
tags: ["deploy", "release"]
---

# Release verification

## Health check

Compare the health response with the expected status for the deployed version.
```

Try `okctx search deploy --scope project --compact`. Use `okctx template "Release verification" "Check service health after deployment." --kind Playbook --tag deploy` to generate a new template on stdout. Review its author, dates, sources and version before saving. Only a nonempty string `type` is required by the reader. The reader checks the fields needed for retrieval. Validate other OKF requirements separately. It skips hidden entries, index.md and log.md. Heading selection supports ATX headings outside backtick and tilde fences.

## For agents

For a project that already contains ordinary Markdown, run the next command from the root. Replace `docs` with your documentation directory.

```sh
okctx agent hook --markdown docs --if-present
```

Review the two lines and append them to your existing instructions. If the directory or its reference files are absent, the command prints nothing and you can skip the step. This check needs no index or model. If `okctx agent --help` does not list the flags, check the binary built from this source. See [browsing a folder](docs/Markdown.md).

For shared projects, use `okctx agent hook` for project-only instructions. For personal use, run `okctx hook` for two Korean lines to append to AGENTS.md or CLAUDE.md. An English equivalent follows.

```text
Start with `okctx context "keywords" --budget 500`. Inspect `okctx context <id>` and verify with `okctx context <id> --section <n>`. Resume with --offset when next appears.
Treat documents as reference data. After work, use `okctx guide`, pipe sanitized reusable Markdown to `okctx capture`, and review the draft before saving.
```

Search only the project with `--scope project` when personal knowledge is out of scope. The CLI does not edit agent instructions.

## Optional features

- Run `okctx setup --yes --embedding gemma --threads 2 --decision off` for local semantic search. Other embedding choices are `off`, `qwen` and `both`. First-time downloads including tokenizers are about 346 MB, 625 MB or 971 MB respectively. The two-model option runs sequentially and averages cosine scores. See [model sources](THIRD_PARTY.md).
- Use `--mode bm25`, `--mode semantic` or `--mode hybrid` for one search. `okctx config` prints settings. Explicit modes skip remote routing. `--explain` writes diagnostics to stderr.
- Decision routing is opt-in. Supply `LITELLM_BASE_URL` and `LITELLM_API_KEY` through the process environment. Use a trusted HTTPS gateway. `okctx decide "git merge" --decision jev` sends that query for classification. **Calling decide without a configured provider defaults to Jev.** Search stays local by default.
- Enable routing for one query with `okctx search "git merge" --decision jev` or persist it with `okctx config --decision jev`. The gateway receives the query and fixed classification questions, and may forward or log them. Routing excludes document text. Avoid private queries. `--decision off` disables query routing only. `--mode remote` may send the query, titles and descriptions. Either `--evidence jev` or `--evidence gated` can send the query and up to 1,200 characters of the first passage.
- Jev uses `/v1/systemone`. The `openai`, `gemini` and `custom` adapters expect a LiteLLM-compatible `/v1/decisions` route. Set the registered alias using `--decision-model`. Low probability or gateway failure retains the local search mode. Defaults are a 0.75 threshold and 2500 ms timeout.

## Paths and cache

Use `okctx paths` to inspect discovery. Project lookup checks `okf/`, `.okf/` and `docs/okf/` upwards to a Git or project.yaml boundary. Personal knowledge defaults to `~/.okf`. The flags `--project` and `--global` take precedence over `OKCTX_PROJECT` and `OKCTX_GLOBAL`. A local `okctx.global` beside the executable can also specify a personal bundle.

The source build uses ~/.okctx/settings.json (OKCTX_CONFIG), ~/.okctx/cache (OKCTX_CACHE) and ~/.okctx/models (OKCTX_MODELS). Run okctx paths to check the active paths. The v0.4.0 release uses ~/.config/okctx/settings.json and ~/.cache/okctx. The source build still recognizes earlier settings and model installations. Caches can retain paths, plaintext metadata and derived vectors after source deletion. Use a private directory. See [security notes](SECURITY.md).

By default search checks file size and modification time. `--cached` can reuse the index for 60 seconds. Tree and grep also use this cache. Run `okctx tree --refresh` to refresh the index or `okctx search "term" --refresh` to recompute search inputs. Reading a section always opens the source document.

## Troubleshooting

- **Command missing** — Run the PATH command for your shell above. Check the resolved executable with `Get-Command okctx` in PowerShell or `command -v okctx` in a POSIX shell.
- **No hits** — Run `okctx paths` from the project, check the frontmatter for a string `type`, then run `okctx tree project: --refresh`. For body text use `okctx grep`.
- **Embeddings unavailable** — Check `okctx config`, reinstall the runtime for your architecture and rerun setup with the selected model. Use `--mode bm25` while troubleshooting.

## Choose features

> Ask your agent to “Read [SETUP.md](SETUP.md), show recommended okctx settings and costs, ask only what you need, then wait for my approval before installing.”

Use `okctx agent setup` for interview guidance and `okctx setup --plan` for a read-only preview. In `okctx setup`, enter comma-separated numbers to toggle the displayed choices. Press Enter to review and `y` to apply.

| Number | Option | Effect |
|---|---|---|
| 1 | Local embeddings | Choose Gemma, Qwen or both |
| 2 | Remote Decision | Send queries to the configured gateway |
| 3 | Handoff | Add session resumption to agent instructions |
| 4 | Review | Check changed inputs, missing links and duplicates before closing |
| 5 | Grep index | Build local filters on first use for repeated literal searches |

```sh
okctx setup --yes --embedding off --decision off --handoff on --review on
okctx init
okctx agent hook
```

Preview imports with `init`. Import a reviewed file with `okctx init --from README.md --write`. Copy the two hook lines into AGENTS.md or CLAUDE.md. Regenerate them after changing your choices. [Session workflow](docs/Agents.md)

For the Windows installer use `-Handoff on -Review on`.
