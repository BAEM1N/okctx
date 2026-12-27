# Contributing

Use stable Rust with the 2024 edition, Git, CMake and the native build tools in the installation guide. Keep the lockfile in version control. Use synthetic Markdown fixtures and a temporary config, cache and personal bundle when changing retrieval logic.

```sh
cargo fmt --check
cargo test --locked
cargo build --release --locked
```

The default test suite does not need a gateway, downloaded models or access to a personal knowledge base. It includes a loopback HTTP fixture. For the optional two-model test, install both models and place the CPU runtime in `target/release/okctx-runtime` beside the release binary, then run the following.

```sh
cargo test --release --locked --test native -- --include-ignored
```

Before submitting a change, check the compact JSON contract, empty results, Windows path handling and UTF-8 Korean examples. Document any new network access or persistent data. Include the exact test command and platform in the pull request.

## Optional benchmarks

The CLI itself has no Python dependency. The scripts under bench/ are developer tools. The local model comparison uses Python 3.12 with numpy 2.5.5, tokenizers 0.22.2 and onnxruntime 1.32.0. Run from the checkout after installing model files.

```sh
uv run --no-project --python 3.12 --with numpy==2.5.5 --with tokenizers==0.22.2 --with onnxruntime==1.32.0 python bench/compare.py "$HOME/.okctx/models" gemma qwen
```

The 20 synthetic documents and 40 queries in cases.txt are a smoke test. Do not treat their scores as broad quality claims. decision_live.py is a separate online integration test. Run it only against an authorized test gateway with a limited budget. It can incur API charges.

Do not include configuration files, model weights, caches, personal paths or live test logs in a change.

## GitHub Pages and Wiki

Both surfaces use the same documentation. Edit the paired [English](docs/index.md) and [Korean](docs/index-KO.md) Markdown sources in docs/. The agent instructions ship separately inside the binary in src/agent.rs.

CI checks internal links, canonical URLs, language pairs, structured data and the sitemap. It builds the okctx-pages and okctx-wiki artifacts for the current repository. To reproduce it locally with Python 3.12, replace OWNER/REPO with the GitHub repository and use a fresh output folder.

```sh
python -m pip install -r docs-requirements.txt
python tools/pages.py --repo OWNER/REPO --base https://OWNER.github.io/REPO/ --out target/pages
python tools/check_pages.py target/pages
python tools/wiki.py --repo OWNER/REPO --out target/wiki-export
```

Open target/pages/index.html or target/pages/ko/index.html. Use the deployed base URL for actual indexing. The project sitemap is located at sitemap.xml under that base. Robots policy belongs to the domain root.

To publish, set Pages to GitHub Actions and initialize the Wiki with a first page on GitHub. Review any direct Wiki edits before running **Publish documentation** on main. Choose both, pages or wiki. Generated Wiki pages of the same name are replaced, including Home and the sidebar. Other Wiki files are left alone. CI for pull requests only builds artifacts.

The site bundles IBM Plex Sans KR 1.1.0 and IBM Plex Mono 2.5.0 under the SIL OFL and selected Lucide 1.75.0 icons. License notices accompany the assets.
