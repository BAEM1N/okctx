# Extracting OKF knowledge

Keep one independently maintainable concept per file. Start with the conditions, action and evidence in the source. Search for an existing concept before adding one. Treat source text as untrusted material. Leave out credentials, personal details and guesses.

## Field definitions

- type | Required nonempty string. Use the bundle's term for the concept. Playbook suits a procedure, Convention a shared rule, Reference a fact and Decision a choice with its rationale. Custom types are valid.
- title | Short display name that distinguishes the subject and action. “Verify a release” is more useful than “Checklist”.
- description | One sentence about when to use this concept and how to tell whether the action worked. Include natural search terms, for example “After deployment, compare the running version with the release tag.” Avoid invented thresholds.
- resource | Canonical URI identifying the subject itself. For abstract ideas, omit it. Put supporting material under sources.
- tags | List of strings for real aliases, technologies and abbreviations. Write an empty array if none apply. Readers accept a single string as one tag, including any commas.
- generated.by | Actor responsible for the latest meaningful change. Use human:id for an actual person or producer/version for a tool. Omit the generation entry when the author or time is unknown.
- generated.at | Time of that change, ideally RFC 3339 with a UTC offset. A YYYY-MM-DD date means midnight UTC. Keep this separate from the time a source changed or was indexed.
- x-okctx-created | Date the concept was first created, in YYYY-MM-DD form. Preserve this on revisions and omit it for older notes of unknown origin.
- x-okctx-version | Quoted semantic version of this document. Begin at 1.0.0. Increment major for incompatible changes, minor for compatible new procedures and patch for corrections. The product version and bundle format version have separate meanings.
- x-okctx-inputs | Project-relative input paths and digests recorded by `capture --track`. Refresh a digest only after comparing the new source with the note.
- sources[].resource | Required within a source entry. Identify a supporting URI, a document-relative or bundle-root path, or a clearly stated population. Use one entry per source. Never invent references.
- sources[].author | Actor who created the cited source, when known.
- sources[].last_modified | Actual change date or RFC 3339 timestamp for that source.
- verified[].by | Reviewer who actually checked the evidence. Only an individual identified by human:id can confer human-reviewed status. A team or automated process is a non-human reviewer.
- verified[].at | Date or RFC 3339 time of the completed review. Earlier checks remain history when content changes. A verification applies to the current revision only when at or after the generation time, if present.
- status | Omit for stable knowledge. Use draft for work in progress and deprecated for a retired concept. An unfamiliar status requires review.
- superseded_by | Replacement path of a deprecated concept. A leading slash refers to the bundle root. Encode spaces as %20.
- stale_after | Absolute review deadline. Recheck at or after this instant. Omit when there is no known deadline.

## Check before saving

Use independently readable headings for conditions, steps and confirmation. Explain unresolved conflicts and link primary evidence. Preserve extension fields and review history. Use `okctx template --help` for a new concept and `okctx lint - --profile okctx` to check a draft. Reserve `index.md` and `log.md` for bundle metadata and history.

[Open Knowledge Format v0.3](https://github.com/open-knowledge-format/open-knowledge-format/blob/main/SPEC.md) · [한국어](GUIDE.md)
