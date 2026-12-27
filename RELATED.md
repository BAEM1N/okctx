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

## Retrieval benchmark · 검색 벤치마크

We put all 40 synthetic notes in one collection. Each row of `bench/cases.txt` (Korean, doc00–19) and `bench/cases.en.txt` (English, doc20–39) contains a title, description, question and short query. The target is the note on that row. The phrase control uses the first two whitespace-separated words of each description, unique in the collection and absent from its title. The short queries include synonyms, spacing changes and mixed-language terms.

한국어와 영어 합성 문서 40개를 한 번에 검색했습니다. 각 행의 제목과 설명으로 문서를 만들고, 같은 행의 질문과 짧은 검색어로 해당 문서를 찾았습니다. 설명의 첫 두 어절을 그대로 검색하는 대조군도 포함했습니다. 이 구절은 제목에 없고 한 문서에만 등장합니다. 짧은 검색어에는 동의어, 띄어쓰기 변형, 다른 언어로 쓴 용어가 섞여 있습니다.

### Results · 결과

Each pair shows Hit@1 / Hit@3 counts out of 20. All four keyword tools scored 20 / 20 in each language on the phrase control. A dash means the test was skipped.

각 칸은 20건 중 정답 문서가 **첫 번째 / 상위 세 개**에 든 횟수입니다. 설명 구절은 네 키워드 도구 모두 두 언어에서 각각 20 / 20을 기록했습니다. 대시는 측정하지 않은 항목입니다.

| Method | KO short | EN short | KO question | EN question |
|---|---:|---:|---:|---:|
| okctx BM25 | 15 / 15 | 18 / 19 | 3 / 6 | 2 / 7 |
| QMD search | 1 / 1 | 11 / 11 | 0 / 0 | 0 / 0 |
| okf-tools keyword | 0 / 0 | 10 / 10 | 0 / 0 | 0 / 0 |
| ripgrep fixed string | 0 / 0 | 0 / 0 | 0 / 0 | 0 / 0 |
| EmbeddingGemma 2 | — | — | 16 / 20 | 18 / 20 |
| Qwen3-Embedding-0.6B | — | — | 6 / 7 | 13 / 20 |

The notes repeat title and description in the body. okctx indexes metadata and adds Hangul syllable pairs. QMD uses its default lexical search. okf-tools indexes the title and body with FTS5 and receives unused zero vectors. The earlier script supplied only a preview for the description. This run populates the body and checks retrieval before scoring. ripgrep searches for the entire query literally, ignoring case, in path order.

문서 본문에도 제목과 설명을 넣었습니다. okctx는 메타데이터를 색인하며 한글은 두 음절씩 겹쳐서 검색합니다. QMD는 기본 키워드 검색을 사용했습니다. 기존 스크립트는 okf-tools에 설명을 미리보기로만 전달했습니다. 이번에는 FTS5에 본문도 넣고 검색 여부를 먼저 검증했습니다. ripgrep은 대소문자를 구분하지 않고 질의 전체가 일치하는 파일을 경로순으로 반환합니다.

The two vector rows use quantized ONNX models on CPU via `bench/encoder.py`. They rank by cosine similarity alone, with model-specific prompts. The corpus is small, hand-written and specific to okctx. Scores cover these queries only. No hybrid ranking, remote decisions, latency or memory measurements are included.

임베딩 두 행은 CPU에서 양자화된 ONNX 모델을 Python으로 실행한 결과입니다. 모델별 입력 형식을 적용하고 코사인 유사도만으로 정렬했습니다. okctx용으로 직접 작성한 소규모 사례라 다른 문서 모음에 일반화하기 어렵습니다. 하이브리드 검색, 원격 Decision, 실행 시간과 메모리 사용량은 평가에서 제외했습니다.

### Reproduce · 재현 방법

[Fixtures, scripts and results.csv · 데이터, 코드, 질의별 순위](https://github.com/BAEM1N/okctx/tree/main/bench)

Windows x64 · okctx 0.4.0 · ripgrep 16.0.0 · Python 3.12.16 · Node.js 26.13.0. Run from the checkout in a Python virtual environment. Append `.exe` to the okctx path on Windows. The first command summarizes the checked-in results using only Python.

저장소 루트에서 Python 가상 환경을 활성화하고 실행합니다. Windows에서는 okctx 경로 끝에 `.exe`를 붙입니다. 첫 명령은 Python 표준 라이브러리만으로 저장된 결과를 집계합니다.

```sh
python bench/report.py bench/results.csv
cargo build --release --locked
python -m pip install numpy==2.5.5 'git+https://github.com/hdean-ssp/okf-tools.git@cd0cbd1d94fe07107d0f5410f27a3c0c4f6453c6'
npm install --prefix target/peer @tobilu/qmd@2.9.0
python bench/compare_keyword.py target/release/okctx target/peer/node_modules/@tobilu/qmd/bin/qmd --out target/keyword.csv
python bench/report.py target/keyword.csv
```

Optional CPU test after installing [both models](https://baem1n.dev/okctx/search.html). Pass the directory containing `gemma/` and `qwen/`. Use a separate Python environment for this step.

[모델 두 개](https://baem1n.dev/okctx/ko/search.html)를 설치한 뒤 별도 Python 환경에서 선택적으로 실행합니다. `gemma/`와 `qwen/`이 있는 상위 폴더를 지정합니다.

```sh
python -m pip install numpy==2.5.5 tokenizers==0.22.2 onnxruntime==1.32.0
python bench/compare_vectors.py "$HOME/.cache/okctx" > target/vectors.csv
python bench/report.py target/vectors.csv
```
