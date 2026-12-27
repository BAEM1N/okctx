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
