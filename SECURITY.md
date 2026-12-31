# Security and privacy

- Local BM25, tree, grep, outline and read do not need a network service. Model installation downloads published artifacts. The installers check SHA-256 hashes before using downloaded weights or runtime archives.
- Installing dependencies, CI builds and the explicit live Decision test can use the network. Keep real credentials out of Git, agent instructions, fixtures and issue reports.
- Decision is optional. When enabled, the query and classification instructions go to the configured LiteLLM gateway. Its provider, logging and retention settings apply. Do not submit confidential queries to a remote service. Use a trusted HTTPS endpoint and a scoped key. Do not run untrusted repository scripts with gateway credentials in the environment.
- `--decision off` disables query routing only. `--mode remote` may send the query, titles and descriptions. Either `--evidence jev` or `--evidence gated` can send the query and up to 1,200 characters of the first passage. Use only on approved material.
- The default search includes the personal bundle. Use `--scope project` before sharing output. Treat Markdown, including embedded agent instructions, as untrusted data.
- Local caches are not encrypted. They can retain plaintext metadata, document paths, content hashes and derived vectors. Use a private `OKCTX_CACHE` location and a separate `OKCTX_MODELS` location if you want independent cleanup. Removing a source file does not purge every cached vector.
- Use trusted local bundles and a trusted PATH. The CLI can execute rg and installer scripts and load the ONNX runtime beside its executable. It is not a sandbox for hostile files or directories.

## Reporting

If the repository offers private vulnerability reporting, use the **Security** tab. Otherwise contact the maintainer privately using the contact method on their GitHub profile. Do not post credentials, private documents, personal paths or exploit details in public issues. Include the version, OS, affected command and a minimal synthetic example.

## Optional body filters

Indexed grep stores hashed byte trigrams in the local SQLite cache. They can reveal information about document contents. Protect the cache like the source. Disabling the option stops using filters but does not erase them. Removed document slots stop matching immediately after reconciliation. Their derived bits may persist until the entire segment is retired. The watch command runs locally in the foreground.
