# Related projects · 관련 프로젝트

[English](README.md) · [한국어](README.ko.md)

These projects approach different parts of local knowledge retrieval. The table summarizes public documentation. Measured results follow below.

각 프로젝트의 공개 문서를 바탕으로 기능과 적용 범위를 정리했습니다. 표 아래에는 직접 측정한 검색 결과를 정리했습니다.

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

## Wiki scale benchmark · 위키 크기별 비교

[MuSiQue-Ans dev v1.0](https://huggingface.co/datasets/dgslibisey/MuSiQue/tree/main) · [Scripts and per-question measurements](https://github.com/BAEM1N/okctx/tree/main/bench)

### From query to returned text · 검색부터 본문 반환까지

We replayed five fixed retrieval policies for the **same 300 MuSiQue questions** at both wiki sizes. Each policy ran once per question. We shuffled their order for each question (seed 42). All 300 attempts count toward the medians, including misses. This tests the tool layer of an agent, with no language model in the loop.

두 위키에 같은 300문항을 사용했습니다. 문항마다 다섯 가지 절차의 순서를 무작위로 섞고 각각 한 번씩 실행했습니다. 실패한 검색도 토큰과 시간 집계에 포함했습니다. 모델 없이 에이전트의 도구 호출만 고정된 순서로 재현했습니다.

| Pages | Policy | Any | All | Tokens P50 | Tokens P95 | ms P50 | ms P95 |
|---:|---|---:|---:|---:|---:|---:|---:|
| 3,593 | rg + read | 13 | 0 | 265 | 596 | 66.41 | 76.3 |
| 3,593 | FTS5 + read | 187 | 1 | 229 | 1,411 | 33.59 | 38.18 |
| 3,593 | okctx + read | 203 | 1 | 219 | 558 | 131.47 | 151.17 |
| 3,593 | FTS5 × 1 | 193 | 0 | 100 | 218 | 1.75 | 4.66 |
| 3,593 | FTS5 × 8 | 270 | 35 | 969 | 1,501 | 2.16 | 5.25 |
| 17,629 | rg + read | 2 | 0 | 253 | 788 | 69.59 | 79.35 |
| 17,629 | FTS5 + read | 172 | 0 | 221.5 | 716 | 38.19 | 46.69 |
| 17,629 | okctx + read | 194 | 1 | 222.5 | 523 | 433 | 469.92 |
| 17,629 | FTS5 × 1 | 186 | 0 | 102 | 218 | 5.59 | 14.06 |
| 17,629 | FTS5 × 8 | 265 | 31 | 940.5 | 1,435 | 6.14 | 14.84 |

- **Any / All** count questions where the returned text contained at least one / every gold (title, paragraph) pair. A title in the shortlist earns no credit. A new query starts from scratch for each method. No gold labels guide selection.
- **Tokens** sum the actual replies to the caller, counting each reply separately. **ms** runs from dispatch through the final decoded response, including subprocess startup and page selection. The timer excludes dataset preparation, index builds, token counting and scoring. P50 is the median. P95 is the 285th smallest of 300 values.
- **Search + read** retrieves up to eight ID/title pairs and opens rank one with the same `okctx read` command for every method. It returns the body without frontmatter. A miss with no candidates stops at search. These generated pages have one heading, so the test does not assess section selection.
- **FTS5 paragraphs** returns one or eight title/paragraph pairs directly. SQLite runs in-process on an in-memory database. rg and okctx start CLI processes. These are workflow timings under different startup costs. They do not isolate ranking speed.
- The policy uses the same tokenizer, question sample, query preprocessing and warm-index convention described below. Token counts exclude instructions, tool inputs, conversation history, reasoning and generated answers. No model or network latency is included. Single-run timings are machine-specific.

정답 문서의 제목과 주석에 지정된 근거 문단이 함께 반환된 경우만 적중으로 판정합니다. Any는 하나 이상, All은 모두 찾은 문항 수입니다. 제목만 맞으면 점수를 주지 않습니다. 토큰은 실제 응답별 토큰 수를 합산했습니다. 시간은 검색 요청부터 마지막 응답을 디코딩할 때까지 측정했습니다. P50은 중앙값, P95는 300개를 오름차순으로 정렬한 285번째 값입니다.

검색 후 읽는 세 방식은 최대 8개 후보 중 첫 페이지를 동일한 `okctx read` 명령으로 엽니다. 제목이 하나뿐인 문서이므로 절 선택 효과는 측정하지 않았습니다. FTS5 문단 검색은 문단을 바로 돌려줍니다. SQLite는 프로세스 내 메모리에서 동작하고 CLI에는 프로세스 시작 비용이 포함됩니다. 도구별 실행 조건이 달라 순위 알고리즘의 속도를 직접 비교할 수 없습니다.

입력 지침, 대화 기록, 모델 추론과 답변, 네트워크 지연은 측정 범위 밖입니다. 색인 생성, 토큰 계산, 채점 시간도 제외했습니다. 시간은 한 Windows 환경에서 한 번 측정한 결과입니다.

#### Paired checks · 같은 질문끼리 비교

| Pages | okctx + read vs | Both hit | Tokens P50 (okctx / other) | ms P50 (okctx / other) |
|---:|---|---:|---:|---:|
| 3,593 | FTS5 + read | 147 | 210 / 210 | 128.99 / 32.91 |
| 3,593 | FTS5 × 1 | 156 | 207 / 90.5 | 129.96 / 1.52 |
| 3,593 | FTS5 × 8 | 196 | 216.5 / 954 | 130.63 / 2.08 |
| 3,593 | rg + read | 13 | 264 / 276 | 129.38 / 67.48 |
| 17,629 | FTS5 + read | 144 | 213.5 / 210.5 | 420.13 / 37.02 |
| 17,629 | FTS5 × 1 | 149 | 212 / 90 | 421.2 / 4.77 |
| 17,629 | FTS5 × 8 | 185 | 217 / 907 | 426.75 / 5.41 |
| 17,629 | rg + read | 2 | 203 / 206.5 | 389.74 / 67.73 |

For each comparison we kept only questions where **both policies returned evidence**. The FTS5 + read comparison also requires the same opened page. The two medians use identical question IDs within each row. Different rows can cover different subsets. This diagnostic complements the full sample, where failed attempts still count.

두 방식 모두 실제 근거를 반환한 질문만 골랐습니다. FTS5 + read 비교에서는 같은 문서를 열었는지도 확인했습니다. 행 안의 두 중앙값은 동일한 질문에서 계산했으며, 행마다 대상 질문이 달라집니다. 전체 결과를 해석할 때 실패 사례가 빠진 이 표만 사용하면 안 됩니다.

### Candidate retrieval · 후보 검색

**What reaches the agent before it opens a page?** We held 300 English questions fixed and expanded the wiki from 3,593 to 17,629 pages. The full ID/title list grew from **52,322 to 259,411 tokens**. This is a reference cost for sending every entry once. An agent can also browse a subset, cache the list or use a search index.

**에이전트가 문서를 열기 전까지 얼마나 읽을까요?** 영어 질문 300개를 고정하고 위키를 3,593쪽에서 17,629쪽으로 늘렸습니다. ID와 제목 목록을 한 번에 전달하면 **52,322토큰에서 259,411토큰**으로 늘어납니다. 목록 일부만 탐색하거나 캐시를 쓰면 비용이 달라집니다.

| Pages | Method | Any@1 | Any returned | All required | Tokens | ms |
|---:|---|---:|---:|---:|---:|---:|
| 3,593 | rg · TSV | 13 | 67 | 4 | 135.5 | 36.56 |
| 3,593 | FTS5 · title | 174 | 224 | 12 | 129.0 | 0.94 |
| 3,593 | FTS5 · title + body | 187 | 269 | 42 | 120.5 | 1.99 |
| 3,593 | okctx · BM25 | 203 | 263 | 32 | 124.0 | 97.18 |
| 3,593 | FTS5 · paragraphs | 208 | 273 | 49 | 969.0 | 2.67 |
| 3,593 | okctx + first page | 203 | 203 | 1 | 304.5 | — |
| 3,593 | okctx + all candidates | 203 | 263 | 32 | 1,850.0 | — |
| 17,629 | rg · TSV | 2 | 23 | 0 | 146.5 | 43.34 |
| 17,629 | FTS5 · title | 155 | 209 | 11 | 130.5 | 2.13 |
| 17,629 | FTS5 · title + body | 172 | 255 | 33 | 122.0 | 6.07 |
| 17,629 | okctx · BM25 | 194 | 252 | 22 | 124.0 | 392.16 |
| 17,629 | FTS5 · paragraphs | 201 | 271 | 45 | 940.5 | 6.79 |
| 17,629 | okctx + first page | 194 | 194 | 1 | 306.5 | — |
| 17,629 | okctx + all candidates | 194 | 252 | 22 | 1,758.0 | — |

A one-off refresh, including the first query and index validation, took 20.38 s and 158.59 s respectively. Both runs used freshly written local Markdown files. The catalog and candidate lists cover navigation only. Opening every suggested page can cost more tokens than retrieving eight passages directly.

새로 작성한 로컬 Markdown 문서를 처음 색인하고 첫 검색과 색인 검증을 마치기까지 각각 20.38초와 158.59초가 걸렸습니다. 후보 페이지를 모두 읽으면 문단 8개를 바로 받는 것보다 더 많은 토큰이 들 수 있습니다.


The larger collection displaced all supporting titles from the okctx shortlist for 11 questions. The other 289 kept the same hit or miss status. The 95th percentile shortlist grew from 141 to 143 tokens.

큰 위키에서는 이전에 찾던 근거가 상위 8개에서 모두 사라진 질문이 11개였습니다. 나머지 289개는 적중 여부가 같았습니다. 후보 목록의 95백분위수는 141토큰에서 143토큰으로 늘었습니다.

### What counts as a hit · 판정 기준

- **Any@1 / Any@8** counts questions with at least one annotated supporting title at rank one or within eight results. **All@8** requires every distinct supporting title. Each count is out of 300. For paragraph search we deduplicate titles after selecting eight passages. A matching title can still contain the wrong paragraph.
- **Tokens** are medians of returned payloads using the Qwen3-Embedding-0.6B tokenizer without truncation or special tokens. We count the catalog line by line and each page separately. The two read scenarios add the original Markdown cost to the shortlist. These are estimates, with no outline, tool wrappers or model output included.
- **ms** measures median warm retrieval time over one run on Windows x64. okctx and rg include process launch. SQLite runs in the same Python process with an in-memory index. Times exclude token counting and index construction. Treat them as observations of these configurations. Timing the read scenarios would require actual file reads.

각 수치는 300문항 중 첫 결과 또는 상위 8개에 근거 제목이 하나 이상 포함된 문항 수입니다. All@8은 필요한 제목을 모두 찾은 경우입니다. 문단 검색도 제목으로 평가하므로 같은 제목의 다른 문단이 적중으로 집계될 수 있습니다. 정답 생성이나 다단계 추론은 평가하지 않았습니다.

토큰은 Qwen 토크나이저로 센 응답량의 중앙값입니다. 문서를 여는 두 시나리오는 후보 목록에 원본 Markdown 토큰을 더한 추정치입니다. 목차, 도구 호출 포맷, 모델 출력은 제외했습니다. 시간은 Windows에서 색인 생성과 토큰 계산을 제외한 1회 실험의 중앙값입니다. CLI는 프로세스 시작을 포함하고 SQLite는 Python 프로세스 내부 메모리에서 실행했습니다.

### Protocol · 실험 조건

1. Shuffle development row indices separately for 2, 3 and 4 hops with one Python RNG seeded at 3. Take 100 per group. The small wiki includes every title in the selected questions' candidate paragraphs, including distractors. The large wiki includes all development titles. Group unique paragraphs under their trimmed title in original order. Use stable IDs, identical content at both sizes and the first 240 characters of the first paragraph as the description. No generated summaries, embeddings or LLM calls.
2. **rg** returns the first eight matching lines of a title-sorted TSV. **SQLite FTS5** ranks matches in the title field or across the title and full body. These return IDs and titles. **FTS5 passages** ranks individual title/paragraph pairs and sends up to eight pairs in full. All three FTS5 variants and rg use OR over non-stopword ASCII terms. The title filter shares FTS5 document length statistics with the body field.
3. **okctx** uses the original question with metadata BM25, project scope, compact output and a limit of eight. Before each timed call the script touches only its temporary immutable index to keep it within the 60-second `--cached` window. A normal invocation after expiry may need to inspect files again. **+first** opens just rank one. **+all** opens all returned candidates.

2·3·4단계 질문을 각각 100개씩 표본으로 뽑았습니다. 작은 위키에는 이 문항들의 오답 후보까지 포함하고 큰 위키에는 개발 세트 전체를 넣었습니다. 같은 제목의 문단을 합쳐 첫 문단 240자를 설명으로 사용했습니다. 두 위키에서 같은 문서의 ID와 내용은 동일합니다.

rg는 제목순 목록에서 먼저 일치한 8개를, FTS5는 제목 또는 전체 문서에서 순위를 매긴 8개를 반환합니다. 별도 문단 비교에서는 제목과 문단 원문을 함께 반환합니다. okctx에는 원래 질문을 그대로 입력하고 메타데이터 BM25로 검색했습니다. 고정된 위키의 임시 색인 파일 시각만 갱신해 60초 캐시가 만료되지 않도록 했습니다. 실제로 캐시가 만료되면 파일 확인 비용이 추가될 수 있습니다.

### Run locally · 재현

Windows x64 · okctx 0.4.0 · ripgrep 16.0.0 · CPython 3.12.16 · SQLite 3.53.1. Use a virtual environment with SQLite FTS5 and ripgrep on PATH. Append `.exe` to the binary path on Windows. The first two commands check the saved measurements without downloading anything.

처음 두 명령은 추가 설치 없이 저장된 결과를 검증합니다. 전체 재실행에는 FTS5 지원 Python, ripgrep, Rust 빌드 환경이 필요합니다. Windows에서는 실행 파일 경로 끝에 `.exe`를 붙입니다.

```sh
python bench/wiki_report.py bench/wiki_results.csv
python bench/workflow_report.py bench/workflow.csv
cargo build --release --locked
python -m pip install tokenizers==0.22.2
curl -fL https://huggingface.co/datasets/dgslibisey/MuSiQue/resolve/main/musique_ans_v1.0_dev.jsonl -o target/dev.jsonl
curl -fL https://huggingface.co/onnx-community/Qwen3-Embedding-0.6B-ONNX/resolve/c25a394dd583836952667c12f008335071b3f43d/tokenizer.json -o target/tokenizer.json
python bench/wiki_scale.py target/dev.jsonl target/release/okctx target/tokenizer.json target/scale.csv
python bench/wiki_scale.py target/dev.jsonl target/release/okctx target/tokenizer.json target/passages.csv --passages
python bench/wiki_report.py target/scale.csv target/passages.csv
python bench/wiki_scale.py target/dev.jsonl target/release/okctx target/tokenizer.json target/workflow.csv --workflow
python bench/workflow_report.py target/workflow.csv
```

SHA-256 · dev `15fa63794d18a94ce12411aca6e2327e65b6e83b0b1490efab3f1962e48abf3b` · tokenizer `def76fb086971c7867b829c23a26261e38d9d74e02139253b38aeb9df8b4b50a`

## Bilingual search · 한국어와 영어 검색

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
