# Third-party components

The source repository contains integration code and pinned download scripts. Model weights and runtime archives are not committed here. Each component retains its own license.

| Component | Use | Source |
|---|---|---|
| USearch 2.26.6 | HNSW candidate selection, Apache-2.0 | [USearch](https://github.com/unum-cloud/USearch/blob/a985f77553d2d58d5ef1516eafaae81480bb3c30/LICENSE) |
| SQLite via rusqlite | Bundled local cache for BM25 postings and normalized embeddings | [rusqlite](https://github.com/rusqlite/rusqlite) · [SQLite](https://sqlite.org/) |
| Tantivy 0.27.0 | Optional local full-text index for `--mode body`, MIT | [Tantivy](https://github.com/quickwit-oss/tantivy) |
| rust-stemmers | English word stems in the full-text index, MIT or BSD-3-Clause | [rust-stemmers](https://github.com/CurrySoftware/rust-stemmers) |
| ONNX Runtime 1.32.0 | Optional local CPU inference. The Windows ZIP includes the runtime DLL, LICENSE and ThirdPartyNotices.txt under okctx-runtime. | [Microsoft ONNX Runtime](https://github.com/microsoft/onnxruntime/tree/v1.32.0) |
| EmbeddingGemma 2 | Optional text-only quantized model | [Model card](https://huggingface.co/google/embeddinggemma-2) · [Pinned ONNX conversion](https://huggingface.co/onnx-community/embeddinggemma-2-ONNX/tree/daa72c51243991dfcaf9f9137d2c573d8f7790c0) |
| Qwen3-Embedding-0.6B | Optional quantized model | [Model card](https://huggingface.co/Qwen/Qwen3-Embedding-0.6B) · [Pinned ONNX conversion](https://huggingface.co/onnx-community/Qwen3-Embedding-0.6B-ONNX/tree/c25a394dd583836952667c12f008335071b3f43d) |
| notify | Optional foreground filesystem events | [notify](https://github.com/notify-rs/notify) |
| rustix | Directory-relative file access on Linux and macOS | [rustix](https://github.com/bytecodealliance/rustix) |
| ripgrep | Optional external command for literal searches | [BurntSushi/ripgrep](https://github.com/BurntSushi/ripgrep) |

Rust dependency versions are pinned in Cargo.lock in the source distribution. The Windows package includes a generated RUST-NOTICES.txt with dependency metadata and available license files. Check each upstream license before redistributing a modified package.
