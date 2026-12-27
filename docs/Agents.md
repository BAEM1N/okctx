# Agent instructions for Codex and Claude Code

[한국어](Agents-KO.md)

## Connect a shared project

Run this command once. Append the two lines it prints to `AGENTS.md` for Codex or `CLAUDE.md` for Claude Code. Keep existing project instructions.

```sh
okctx agent hook --lang en
```

The binary includes the instructions. Agents can fetch more detail on demand, even without a bundle or network access.

| Task | Command |
|---|---|
| Choose scope and output size | `okctx agent context` |
| Verify and cite evidence | `okctx agent evidence` |
| Review knowledge before saving | `okctx agent capture` |

## Personal use

`okctx hook` prints a shorter Korean instruction that uses the configured provider and searches both bundles. Use it only if personal notes may be included. A project scope restricts which documents are searched. The independent `--decision off` flag keeps queries off the gateway.

## Walk through a release check

Suppose the question is “Which identifier should I verify before rollout?” Use the supplied example from the package root.

```sh
okctx context deploy --scope project --decision off --budget 500
okctx context project:release.md --scope project --decision off
okctx context project:release.md --scope project --decision off --section 2
```

A grounded answer is “Compare the running build ID with the release tag. Pause if they differ (project:release.md, §2, Check the version).” No live deployment was checked. Stop when the evidence answers the question.

## After the task

Skip transient logs, private inputs and unconfirmed hypotheses. Search for the same procedure before creating a new file. Follow [Capture](Capture.md) to draft a change. For conflicting results, follow [Evidence](Evidence.md).
