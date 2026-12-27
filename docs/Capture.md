# Capture and revise OKF knowledge

[한국어](Capture-KO.md)

## Extract one reusable fact

Start with a sanitized UTF-8 note containing one H1 and a single line describing when it applies. Use separate headings for actions and evidence. Save this example as `note.md` outside the bundle.

```markdown
# Release gate

Check the running build before announcing a release.

## Verification

Compare the running build ID with the release tag.
```

## Draft and save

In a POSIX shell, run `okctx capture --kind Playbook --tag release < note.md`. In PowerShell 7, run `Get-Content -Raw -Encoding utf8 note.md | okctx capture --kind Playbook --tag release`. Review stdout. To create a new project file, add `--save gate.md` to the capture arguments. Run `okctx context "Release gate" --refresh --scope project --decision off`.

## Field decisions

- Use Playbook for steps, Convention for rules, Decision for a choice and rationale, Reference for facts.
- Use `--description` when the lead is unsuitable. Use `--tag` for searchable aliases. A source is an actual reference supplied with `--source`. A resource identifies the subject itself.
- `generated.by` defaults to the CLI version. Supply `--author team:ops` only if warranted. The generation date tracks revision time. The creation date tracks the first draft. Neither proves verification.
- Start at 1.0.0. Use a minor bump for new compatible steps and a major bump when prior instructions no longer apply.

## Revise without losing history

Provide the complete new body with `--update project:gate.md --version 1.1.0` instead of `--save`. Review the output against the original. Capture preserves the creation date and extensions, removes obsolete verification claims and defaults to a patch bump. Never redirect onto the input file. Keep the previous revision in version control.

## Import and revise existing knowledge

Run `okctx init` at the project root to preview README.md, CONTRIBUTING.md, AGENTS.md and CLAUDE.md. `okctx init --from README.md --write` creates a Markdown snapshot with a title, description and input digest. Repeat --from for additional reviewed Markdown sources. Each file is processed independently. Review the entire source for secrets first. Original relative links are copied verbatim and may need adjustment. A repeat run skips existing notes and reports review when the source changes. It never overwrites an import.

For a note based on local files, add `--track Cargo.toml` or repeat --track. Use visible project-relative paths with forward slashes and files up to 1 MiB. The project root is the parent of the bundle, or the parent of docs for docs/okf. This records a content digest. It cannot establish factual correctness.

1. Run `okctx context project:gate.md --inspect`. Copy the revision digest from the first row.
2. Pipe a complete revised Markdown body to `okctx capture --update project:gate.md` and check the draft. Explicitly repeat --track to refresh snapshots after checking changed inputs.
3. To save, repeat with the same input and append `--apply --expect DIGEST`. A changed revision is rejected. This guarded write works on project notes only. Use version control for history. New-file publication requires hard-link support.
4. Prior verification is removed on revision. Set `--verified-by team:ops` only for a review actually completed today. This is a declaration, not a signature.
