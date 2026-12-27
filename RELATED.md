# Related projects · 관련 프로젝트

[English](README.md) · [한국어](README.ko.md)

These projects approach different parts of local knowledge retrieval. This is a feature comparison based on their public documentation, not a performance ranking.

각 프로젝트의 공개 문서를 바탕으로 기능과 적용 범위를 정리했습니다. 같은 데이터로 속도나 정확도를 비교한 결과는 아닙니다.

| Project | What to look at | 살펴볼 기능 |
|---|---|---|
| [okf-tools](https://github.com/hdean-ssp/okf-tools) | A Python CLI and library for maintaining OKF concepts, searching with BM25 and local embeddings, and following links. | OKF 개념의 생성·수정, 로컬 하이브리드 검색, 링크 탐색을 한 도구에서 처리합니다. |
| [okfcli/okf](https://github.com/okfcli/okf) | A Go toolkit for validation, linting and graph inspection. Its schema command lets agents discover the CLI contract. | 번들 검증과 그래프 점검에 적합합니다. 명령과 출력 형식을 기계가 읽을 수 있도록 제공하는 방식이 참고할 만합니다. |
| [okf-rs](https://github.com/jyjeanne/okf-rs) | A Rust tool that analyzes code and generates an OKF knowledge base with symbol relationships. | 소스 코드의 심볼과 관계를 추출해 OKF 문서로 만드는 과정에 초점을 둡니다. |
| [QMD](https://github.com/tobi/qmd) | A local Markdown search engine with full-text BM25, vector retrieval, query expansion and reranking. | 일반 Markdown 본문까지 검색하고 여러 검색 결과를 합쳐 다시 정렬합니다. |
| [mentu-navigator](https://github.com/mentu-ai/mentu-navigator) | A repository navigator that identifies relevant ranges to read and documents its retrieval evaluation. | 에이전트가 읽을 파일 범위를 좁히고 검색 성능을 평가하는 접근을 보여 줍니다. |

## Where okctx fits

Use okctx when the knowledge already lives in Markdown with typed frontmatter and the caller needs a small, inspectable response. The same scoped ID works for search, outline and section reads. BM25 ranks metadata. Literal body matches use grep. Embeddings are optional and use only the title and description.

okctx는 문서에 이미 type이 있는 프로젝트에서 필요한 절을 찾아 읽는 데 초점을 둡니다. 검색 결과의 ID를 목차 조회와 원문 읽기에 그대로 씁니다. BM25는 메타데이터를 검색하고, 본문에서 정확한 문구를 찾을 때는 grep을 사용합니다. 선택 기능인 임베딩은 제목과 설명만 사용합니다.

For the data format, see the [Open Knowledge Format specification](https://github.com/open-knowledge-format/open-knowledge-format/blob/main/SPEC.md). The projects listed here are independent. No cross-tool interoperability test is implied.

## Korean keyword smoke test · 한국어 키워드 검색 실험

On Windows x64, each tool received the same 20 synthetic Korean notes, one exact title and one short variant per note. Counts show whether the expected file was first. All 20 exact titles matched for every tool. The short queries include compounded words, spacing changes and synonyms.

| Tool | Exact title / 제목 | Short query / 짧은 표현 |
|---|---:|---:|
| okctx (BM25) | 20/20 | 15/20 |
| ripgrep (literal, sorted by path) | 20/20 | 0/20 |
| okf-tools (keyword) | 20/20 | 0/20 |
| QMD (search) | 20/20 | 1/20 |

This checks a small Korean fixture designed for okctx. It does not measure general relevance, semantic retrieval or production latency. The tools index different fields. ripgrep returns literal matches in path order. okf-tools uses its FTS5 index with an unused zero vector for each record. No embeddings or remote routing were used. Timing includes process startup and is sensitive to system load.

한국어 합성 문서 20개에 제목과 짧은 검색어를 각각 한 번씩 입력하고 기대한 문서가 첫 결과인지 확인했습니다. 도구마다 색인 필드가 다르며 ripgrep은 경로순으로 정렬했습니다. okctx 개발용 소규모 사례라 일반적인 정확도나 의미 검색 성능을 대표하지 않습니다. 실행 시간에는 프로세스 시작 비용이 들어갑니다.

To reproduce from the source checkout, use Python 3.12 in an isolated environment, Node.js, ripgrep and a release build. The script prints tool, query group, count, top-1 hits, top-3 hits and median milliseconds. The Windows executable ends in `.exe`.

```sh
cargo build --release --locked
python -m pip install 'git+https://github.com/hdean-ssp/okf-tools.git@cd0cbd1d94fe07107d0f5410f27a3c0c4f6453c6'
npm install --prefix target/peer @tobilu/qmd@2.9.0
python bench/compare_keyword.py target/release/okctx target/peer/node_modules/@tobilu/qmd/bin/qmd
```
