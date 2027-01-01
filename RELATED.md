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
| [ck](https://github.com/BeaconBay/ck) | A grep-style Rust CLI with BM25, semantic and hybrid search over code and documents. | grep처럼 쓰는 Rust CLI로 키워드·의미·혼합 검색을 제공합니다. |
| [semtools](https://github.com/run-llama/semtools) | Semantic search with small static embeddings, plus document parsing. | 작은 정적 임베딩으로 의미 검색을 하고 문서 변환 명령도 제공합니다. |
| [mentu-navigator](https://github.com/mentu-ai/mentu-navigator) | A repository navigator that identifies relevant ranges to read and documents its retrieval evaluation. | 에이전트가 읽을 파일 범위를 좁히고 검색 성능을 평가하는 접근을 보여 줍니다. |

## Where okctx fits

Use okctx when the knowledge already lives in Markdown with typed frontmatter and the caller needs a small, inspectable response. The same scoped ID works for search, outline and section reads. BM25 ranks metadata by default, `--mode body` ranks complete documents, and grep finds literal text. Embeddings are optional and use only the title and description.

okctx는 문서에 이미 type이 있는 프로젝트에서 필요한 절을 찾아 읽는 데 초점을 둡니다. 검색 결과의 ID를 목차 조회와 원문 읽기에 그대로 씁니다. 기본 BM25는 메타데이터를, `--mode body`는 문서 전체를 검색합니다. 본문에서 정확한 문구를 찾을 때는 grep을 사용합니다. 선택 기능인 임베딩은 제목과 설명만 사용합니다.

For the data format, see the [Open Knowledge Format specification](https://github.com/open-knowledge-format/open-knowledge-format/blob/main/SPEC.md). The projects listed here are independent. No cross-tool interoperability test is implied.

## EnterpriseRAG-Bench, 512k documents · 51만 문서 비교

[Per-question results](bench/enterprise.csv) · [Recompute the tables](bench/enterprise_report.py) · [Dataset](https://github.com/onyx-dot-app/EnterpriseRAG-Bench)

Questions come from EnterpriseRAG-Bench (MIT), a synthetic company wiki with 511,958 unique documents. We tuned `--mode body` on 250 questions and ran the other 250 once, after the ranking was fixed. Answers and grades use the same model, `deepseek-v4.1-flash`, with the benchmark's grading prompt. We skipped its step that corrects the reference documents, so these scores are not comparable with its leaderboard.

EnterpriseRAG-Bench(MIT)는 가상 회사의 문서 511,958건으로 만든 평가 자료입니다. 250문항으로 `--mode body`를 조정하고, 순위 방식을 확정한 뒤 나머지 250문항을 한 번 실행했습니다. 답변과 채점에는 같은 모델 `deepseek-v4.1-flash`와 공식 채점 프롬프트를 썼습니다. 정답 문서를 보정하는 단계는 생략했으므로 공식 순위표와 직접 비교할 수 없습니다.

### Agents that search for themselves · 에이전트가 직접 검색할 때

The same agent gets one search tool and a page reader, for up to 25 turns. All rows answer the same 50 test questions.

같은 에이전트에 검색 도구 하나와 문서 읽기 도구를 주고 최대 25번까지 호출하게 했습니다. 모든 행은 같은 시험용 50문항의 결과입니다.

| Search tool | Correct | Mean tokens | Median tokens |
| --- | ---: | ---: | ---: |
| okctx `--mode body` | 90% | 169,341 | 69,793 |
| QMD 2 keyword search | 86% | 171,138 | 40,591 |
| grep | 80% | 466,697 | 173,367 |

okctx used 63.7% fewer tokens than grep (95% interval 43.6 to 77.7). Its accuracy was 10.0 points higher, but the interval of −2.0 to 22.0 includes zero. okctx and QMD are tied on both measures. On all 250 test questions the okctx agent answered 85.6% correctly with 206,091 tokens on average. We ran grep and QMD on the 50 questions only.

okctx는 grep보다 토큰을 63.7% 적게 썼습니다(95% 구간 43.6~77.7). 정답률은 10.0%p 높지만 구간이 −2.0~22.0이라 차이가 있다고 단정할 수 없습니다. okctx와 QMD는 두 지표 모두 우열을 가릴 수 없습니다. 시험용 250문항 전체에서 okctx 에이전트의 정답률은 85.6%, 평균 토큰은 206,091개였습니다. grep과 QMD는 50문항만 실행했습니다.

### Answering from the top three · 상위 3건만 읽고 답할 때

| Retrieval, 250 questions | Correct | Mean tokens |
| --- | ---: | ---: |
| okctx `--mode body` | 64.0% | 6,796 |
| okctx body search before proximity ranking | 57.6% | 6,476 |
| SQLite FTS5 over full text | 56.0% | 6,250 |

Proximity ranking adds 6.4 points (95% interval 2.8 to 10.4) and costs 4.9% more tokens. Against FTS5 the gain is 8.0 points (3.6 to 12.8) for 8.7% more tokens. One search costs far less than an agent and misses many more answers.

단어 간 거리를 반영한 순위는 정답률을 6.4%p 높이고(95% 구간 2.8~10.4) 토큰을 4.9% 더 씁니다. FTS5와 비교하면 8.0%p 높고(3.6~12.8) 토큰은 8.7% 많습니다. 한 번만 검색하면 에이전트보다 훨씬 저렴하지만 놓치는 답도 많습니다.

Share of reference documents found, 238 test questions that have them · 정답 문서가 있는 시험용 238문항의 검색률

| okctx mode | Top 1 | Top 3 | Top 10 |
| --- | ---: | ---: | ---: |
| Default BM25, metadata | 31.2% | 39.9% | 49.7% |
| `--mode body` | 50.8% | 64.3% | 77.8% |

### Inside omp · omp에 연결했을 때

We connected okctx to omp as an MCP server and asked 65 of the development questions, once per setup. The first row has only omp's own file tools. The model is the same `deepseek-v4.1-flash-eco`, for answers and grades. These questions were also used while building the features, so read the table as a check on a real agent, not as a held-out score.

omp에 okctx를 MCP로 연결해 개발용 65문항을 경우마다 한 번씩 풀었습니다. 첫 줄은 omp의 기본 파일 도구만 썼습니다. 답변과 채점 모델은 위와 같은 `deepseek-v4.1-flash-eco`입니다. 기능을 만들 때도 쓴 문항이므로 별도 시험 점수가 아니라 실제 에이전트에서의 동작 확인으로 봐야 합니다.

| Setup | Correct | Mean tokens | Median tokens |
| --- | ---: | ---: | ---: |
| omp alone | 75.4% | 5,863,854 | 1,539,206 |
| omp + okctx, titles by default | 86.2% | 2,377,991 | 136,700 |
| omp + okctx, quotes by default, `also`, `--no-repeat` | 87.7% | 2,086,792 | 187,357 |

Against omp alone, the last setup used 64.4% fewer tokens (95% interval 44.5 to 78.2) and scored 12.3 points higher (3.1 to 23.1). The two okctx rows are not separable: 1.5 points (−4.6 to 7.7) and 12.2% fewer tokens (−29.6 to 37.2), with a higher median. A few long searches dominate the mean.

omp만 쓸 때보다 마지막 구성은 토큰이 64.4% 적고(95% 구간 44.5~78.2) 정답률이 12.3%p 높았습니다(3.1~23.1). 두 okctx 구성끼리는 차이를 확정할 수 없습니다. 정답률 차이는 1.5%p(−4.6~7.7), 토큰 절감은 12.2%(−29.6~37.2)이고 중앙값은 오히려 높습니다. 오래 헤맨 몇 문항이 평균을 크게 좌우합니다.

### Whole questions as the query · 질문을 그대로 넣을 때

A smaller set lets every tool finish indexing: 3,000 documents, including every reference document for 100 test questions. Each tool receives the full question and runs once per query on a CPU-only container with three cores. Times cover one CLI process.

모든 도구가 색인을 마칠 수 있도록 시험용 100문항의 정답 문서를 모두 포함한 3,000건으로 비교했습니다. 질문을 그대로 넣고 CPU 3코어 컨테이너에서 질문마다 한 번 실행했습니다. 시간은 CLI 프로세스 하나의 전체 시간입니다.

| Tool | Top 3 | Top 10 | Median time | Indexing |
| --- | ---: | ---: | ---: | ---: |
| ck 0.8.1 `--lex` | 89.6% | 97.3% | 253 ms | 14 s |
| okctx `--mode body` | 86.0% | 95.3% | 50 ms | 4 s |
| okctx default BM25 | 69.3% | 82.0% | 15 ms | same index |
| ck `--hybrid`, bge-small | 68.2% | 76.5% | 2,080 ms | 54 min |
| ck `--sem`, bge-small | 66.2% | 76.4% | 1,367 ms | same index |
| semtools 3.0.1 | 48.5% | 62.2% | 5,091 ms | 30 s |
| QMD 2 `search` | 2.0% | 2.0% | 257 ms | 9 s |

- QMD's keyword search requires every term, so 98 of 100 full questions returned nothing. Give it short queries, as the agent above did. We did not test its vector search or reranking.
- ck keyword search and okctx are close here. With 100 questions this gap does not show that either one is better.
- On all 511,958 documents okctx built the body index in 146 seconds. ck had not finished its keyword index after two hours. QMD finished, but several runs were killed at the container's 5 GB memory limit and had to resume.

- QMD 키워드 검색은 모든 단어가 들어 있는 문서만 찾으므로 질문 100개 중 98개에서 결과가 없었습니다. 위의 에이전트처럼 짧은 검색어를 넣어야 합니다. QMD의 벡터 검색과 재정렬은 시험하지 않았습니다.
- 이 조건에서 ck 키워드 검색과 okctx는 비슷합니다. 100문항의 차이만으로 어느 쪽이 낫다고 할 수 없습니다.
- 전체 511,958건에서 okctx는 본문 색인을 146초에 만들었습니다. ck는 키워드 색인을 두 시간 안에 마치지 못했습니다. QMD는 색인을 마쳤지만 컨테이너의 메모리 한도 5GB에서 여러 번 종료되어 이어서 실행했습니다.

## Wiki scale benchmark · 위키 크기별 비교

[MuSiQue-Ans dev v1.0](https://huggingface.co/datasets/dgslibisey/MuSiQue/tree/main) · [Scripts and per-question measurements](https://github.com/BAEM1N/okctx/tree/main/bench)

### Bounded evidence · 예산 안에서 근거 전달

[CLI benchmark](bench/evidence.py) · [Raw results](bench/evidence.csv) · [Offline checks](bench/evidence_report.py)

**What changed.** The older study below estimated a payload after timing search. This study times a single real `context` process per policy, including opening the selected Markdown files and serializing the final response. Only stdout is sent to the agent. Diagnostics on stderr identify the full ranked list before the reading policy is applied. The CLI itself uses a byte budget. The independent Qwen tokenizer counts every returned JSON response including its envelope, IDs, continuation offset if present, and trailing newline.

**Protocol.** Windows x64, 40 synthetic one-passage notes, 20 per language, one short query and one natural question per note. The body repeats the title and description. We warm the Gemma embedding for each query, then shuffle six policies with seed 42. Every timed command uses the project scope, a three-candidate cap, 4,096 bytes, local routing and diagnostic output. Both model inference on cache miss and answer generation are excluded. Other local tasks ran concurrently. Each method runs once per query. The p95 uses the 76th smallest time of 80. Small timing gaps do not establish a general speedup.

| Policy, 80 queries | Passages sent | Total stdout tokens | Sum of elapsed seconds |
| --- | ---: | ---: | ---: |
| Dense / all | 240 | 8,393 | 5.75 |
| BM25 / all | 136 | 5,065 | 4.76 |
| Hybrid / all | 240 | 8,397 | 5.84 |
| Adaptive / first | 80 | 3,639 | 5.91 |
| Adaptive / auto | 135 | 5,333 | 5.87 |
| Adaptive / all | 240 | 8,393 | 5.99 |

Every adaptive query took the semantic route. Auto sent one passage 50 times, two passages five times, and three passages 25 times. Exact labels and structured identifiers are covered by functional tests only. Timings come from the development build before the final routing refactor and budget guard. The fixture fits the guard in all cases.

이번 표본의 적응형 검색은 80건 모두 의미 검색을 선택했습니다. 자동 정책에서 본문 한 개를 보낸 경우는 50건, 두 개는 5건, 세 개는 25건이었습니다. 제목 일치와 식별자 분기는 기능 테스트로 확인했습니다. 시간은 최종 코드 정리와 읽기 예산 검사 보완 전의 개발 빌드로 측정했습니다. 모든 응답은 예산 안에 들어왔습니다.

**Scoring.** Hit@1 and Hit@3 use the target ID in the ranked candidates. Evidence requires its actual body in the JSON. Missing hits and empty results are included. The script checks every body against its source. Across the adaptive policies the candidate ranking is fixed. First opens one body. Auto reads until the first adjacent semantic score gap of at least 0.04. All opens the full shortlist when it fits. These are first-response measurements. A continuation is a separate call with its own cost. We used this small development corpus to design the experiment. It is not a held-out test of generalization.

기존 실험은 검색을 끝낸 뒤 전달할 데이터를 추정했습니다. 이번 실험은 CLI 시작부터 파일 읽기와 최종 JSON 반환까지 실제 시간을 측정했습니다. 에이전트에 전달하는 표준 출력만 Qwen 토크나이저로 셌습니다. 적중은 진단 출력의 후보 ID에서 계산했고, 근거 전달은 반환된 본문과 원문이 일치할 때만 인정했습니다. 후속 호출과 답변 생성은 제외했습니다. 같은 데이터로 실험을 설계했으므로 별도 프로젝트에서의 성능을 보장하지 않습니다.

```sh
# Validate the published rows offline, Python 3.12, no model required.
python bench/evidence_report.py

# Measure a fresh run with the CPU runtime, Gemma and the tokenizers package installed.
cargo build --release --locked
python bench/evidence.py target/release/okctx /path/to/qwen/tokenizer.json new.csv
python bench/evidence_report.py new.csv
```

### Earlier search and payload simulation · 이전 검색 및 전달량 추정

[Reproduction script](bench/methods.py) · [Paired rows](bench/methods.csv)

We generated 40 one-passage Markdown notes from the two case files below. Each note's only passage consists of its title and description. Each note has a natural question and a short query. All methods search the same project scope through the Rust CLI, with decision routing off and a three-result cap. Dense retrieval represents the retrieval step of Naive RAG. It uses EmbeddingGemma 2 and exact cosine search. BM25 uses okctx's tokenizer and metadata weights. Hybrid uses the default weighted combination. There is no generation, independent RAG framework, or LLM judge.

Each query first warms the vector cache. The three searches then run in seeded random order. Times cover process startup through compact search output on Windows x64. They exclude initial inference, reading pages and generation. Other local work ran concurrently. The two hybrid rows reuse one search. To compare context policies we count Qwen tokens in compact JSON containing up to three original passages, or the three ID/title pairs plus the first passage. Each note is one short passage, so list overhead can outweigh savings. Delivered counts require the target passage, even when the title alone appears in the shortlist. A miss or empty BM25 result still contributes to medians.

한국어와 영어 메모 40개에 자연어 질문과 짧은 검색어를 하나씩 붙였습니다. 모든 방법이 같은 제목과 설명을 검색합니다. Naive RAG의 검색 단계는 Gemma 전수 검색으로, BM25는 okctx의 메타데이터 가중치로, 하이브리드는 기본 결합식으로 구현했습니다. 별도 프레임워크나 생성 모델을 평가하지 않았습니다.

질문별로 임베딩을 미리 계산한 뒤 검색 순서를 섞었습니다. Windows에서 프로세스 시작부터 후보 출력까지 측정했고 다른 작업도 동시에 실행됐습니다. 두 하이브리드 행은 한 번의 검색을 공유합니다. 토큰은 본문 최대 3개 또는 후보 목록과 1위 본문을 담은 JSON을 Qwen 토크나이저로 계산했습니다. 제목만 전달한 경우 근거 전달 성공으로 세지 않았습니다. 빈 응답도 중앙값에 포함하므로 토큰 수는 적중 수와 함께 읽어야 합니다.

```sh
cargo build --release --locked
# Install the Gemma runtime/model first. The tokenizer is only for counting.
python bench/methods.py target/release/okctx /path/to/qwen/tokenizer.json methods.csv
```

#### Paired checks · 대응 비교

Run `python bench/methods_report.py` with Python 3.12 to validate all 320 rows offline. The first 20 notes are Korean, followed by 20 English notes. The p95 column uses the 76th ordered observation out of 80. Other local tasks overlapped these measurements. The observed tail latency should not be treated as a service guarantee.

| Method | Natural KO / EN (each 20) | Short KO / EN (each 20) | Search p95 (ms) |
| --- | ---: | ---: | ---: |
| Dense | 16 / 18 | 20 / 20 | 362.10 |
| Hybrid | 8 / 9 | 19 / 19 | 301.34 |
| BM25 | 3 / 2 | 15 / 18 | 262.67 |

Dense minus hybrid Hit@1 was +23.75 percentage points. A paired bootstrap over documents (10,000 draws, seed 42, keeping both queries per note) gives a descriptive 95% interval of +15 to +32.5 points. This measures variation within these authored notes. It does not establish performance on other projects. The two hybrid policies trade 19 missed passages for a 10.5-token reduction in the median. A second read is necessary when the first note is insufficient.

`python bench/methods_report.py`로 320행의 문항 대응 관계를 검증하고 언어별 1위 적중과 검색 지연의 95백분위수를 계산합니다. 한 문서에 속한 두 질문을 묶어 1만 회 재표집했습니다. 벡터 검색과 하이브리드의 1위 적중률 차이는 23.75%p이고, 이 표본 안에서의 95% 부트스트랩 구간은 15~32.5%p입니다. 다른 프로젝트의 성능을 예측하는 구간은 아닙니다.

#### Research and implementations · 관련 연구와 구현

- [BEIR](https://arxiv.org/abs/2104.08663) compares retrieval across 18 datasets. We retain BM25 as a baseline and report the bilingual fixture separately from MuSiQue. These are local experiments, not BEIR scores.
- [Adaptive-RAG](https://arxiv.org/abs/2403.14403) studies routing by question complexity. The bounded experiment above uses a local score-gap rule to vary the number of passages. It does not train a router or assess answer correctness.
- [Lost in the Middle](https://arxiv.org/abs/2307.03172) studies how evidence position affects model behavior. Sending the right passage is a retrieval metric. It does not prove that a model used it correctly.
- [Tantivy](https://github.com/quickwit-oss/tantivy) and [sqlite-vec](https://github.com/asg017/sqlite-vec) are implementation references for Rust text indexing and SQLite vector search. Neither is linked into okctx or timed in this experiment.
- [NVIDIA Auto Ontology](https://github.com/NVIDIA/auto-ontology) separates building context, using it and measuring its effect on agent answers. The small agent pilot below uses a separate task and cannot be inferred from retrieval scores.

후속 에이전트 실험에서는 같은 모델·질문·근거와 출력 예산을 유지하고, 첫 문서만 읽는 방식과 근거가 부족할 때 두 번째 문서를 여는 방식을 비교합니다. 정답률과 근거 일치율, 도구 호출 횟수, 입력 토큰, 전체 시간을 함께 기록해야 합니다. 위 논문과 프로젝트는 설계 참고 자료입니다.

### Windows working set · Windows 메모리와 검색 시간

[Raw paired measurements](bench/system.csv). On Windows x64, we compared 39e30aa with the read-only shortlist path using the same 17,629-page cache snapshot and 300 questions from the incremental experiment. The new path reads document IDs and lengths from a path-ordered SQLite index and fetches path strings and metadata only for the final hits. The benchmark reused a prebuilt index. Initial index creation, including the extra index storage, is outside this measurement. Both binaries share the database, and the process order is randomized for each pair (seed 42). All 300 ordered result lists matched.

| Cached BM25 | Median (ms) | p95 (ms) | Median peak working set (KiB) |
| --- | ---: | ---: | ---: |
| 39e30aa | 62.60 | 71.78 | 11,592 |
| Read-only index | 59.28 | 69.36 | 10,430 |

Each observation launches a fresh process with `search --mode bm25 --decision off --scope project --limit 8 --compact --cached`. Peak working set comes from Windows GetProcessMemoryInfo after process exit. It includes resident shared and mapped pages and is distinct from private heap size. The p95 is the 285th ordered observation. Timings reflect the host load of this run. The bilingual retrieval comparison above was recorded separately during development, before final index selection and partial sorting.

17,629개 문서와 같은 질문 300개를 사용한 별도 실험입니다. 문서 경로 순으로 정렬된 색인에서 ID와 길이를 읽고 상위 결과에 대해서만 파일 경로와 메타데이터를 가져왔습니다. 두 버전의 순위는 300건 모두 일치했습니다. 실행별 최대 작업 집합에는 공유·매핑된 페이지가 포함됩니다. 초기 색인 생성 시간과 디스크 비용은 제외했습니다. 위 한·영 검색 기법 실험과 측정 시점이 다릅니다.

### Incremental BM25 · 증분 색인

The initial incremental index (0df76db) regressed against 6464a17 on the larger wiki (192.02 vs 148.57 ms). We then replayed the same 300 questions against a copy of the 17,629-page SQLite cache. Each pair ran in randomized order (seed 42), with separate CLI processes and cached metadata. [lookup.csv](bench/lookup.csv) compares 0df76db (old) with the batched length lookup and partial sort (new). Median latency fell from 192.91 to 88.14 ms. All ordered lists matched, including 252/300 supporting-title hits at eight. The two runs had different background loads. Compare within each pair only.

첫 증분 색인은 17,629개 문서에서 기존 SQLite 버전보다 느렸습니다(148.57 → 192.02ms). 같은 색인 사본과 300문항으로 문서 길이 일괄 조회와 부분 정렬 적용 전후를 다시 측정했습니다. 문항별 실행 순서를 섞고 매번 CLI를 실행했습니다. 중앙값은 192.91 → 88.14ms였고 300개 목록의 순서가 같았습니다. 상위 8개에 근거 제목이 포함된 질문은 252개였습니다. 실험별 시스템 부하가 달라 각 실험 안에서 비교해야 합니다.

### Vector candidates · 벡터 후보 검색

On Windows x64, we took the first 512 unique MuSiQue dev titles with up to 80 description characters. For 16 questions we warmed the Qwen3 query cache and alternated which search ran first. HNSW returned 64 candidates for full-precision scoring. The top-eight sets overlapped in **128/128** slots. Median CLI times were 122.11 ms with HNSW and 127.49 ms with exact search. The first call including encoding took 126.26 s. This small sample measures agreement with exact search, not answer accuracy or a general speedup. A separate synthetic test on 4,096 random vectors recovered 186/192 neighbors in one run.

Windows에서 MuSiQue 개발 세트의 제목 512개와 설명 앞 80자를 사용했습니다. 질문 16개를 Qwen3로 미리 임베딩한 뒤 두 방식의 실행 순서를 번갈아 바꿨습니다. 후보 64개를 다시 채점한 상위 8개 집합은 전체 순회와 128개 모두 일치했습니다. 중앙값은 HNSW 122.11ms, 전체 순회 127.49ms였습니다. 최초 임베딩을 포함한 첫 호출은 126.26초가 걸렸습니다. 소규모 결과 일치도 실험이므로 정답률이나 일반적인 속도 향상으로 해석할 수 없습니다. 별도 합성 벡터 4,096개 실험에서는 이웃 192개 중 186개를 찾았습니다.

```sh
cargo build --release --locked
python bench/vector_recall.py musique_ans_v1.0_dev.jsonl target/release/okctx
cargo test --release --locked recall_probe -- --ignored --nocapture
python tools/benchmark_chart.py
```

### Initial SQLite index (6464a17) · 첫 SQLite 역색인

**BM25.** We ran the pre-change executable from 6d2890e and the SQLite build on each question in randomized order (seed 42). The two builds shared a warm, immutable metadata cache. The new build also had a prebuilt SQLite index. Each measurement includes process startup and the compact top-eight response. No model or page read is involved. Other local work overlapped the run. These figures describe one Windows x64 workstation.

두 빌드에 같은 질문을 입력하되 실행 순서는 문항마다 섞었습니다. 메타데이터와 SQLite 색인은 준비된 상태입니다. CLI 실행부터 후보 8개를 받기까지 측정했습니다. 색인 생성과 본문 읽기는 제외했습니다. 다른 작업이 함께 실행된 Windows PC 한 대의 결과입니다.

| Pages | Build | Median ms | P95 ms | Any@1 | Any@8 |
|---:|---|---:|---:|---:|---:|
| 3,593 | old | 113.89 | 121.33 | 203 | 263 |
| 3,593 | new | 70.90 | 81.38 | 203 | 263 |
| 17,629 | old | 405.73 | 429.62 | 194 | 252 |
| 17,629 | new | 134.28 | 151.43 | 194 | 252 |


The CLI uses its own BM25 weights and Korean tokenizer. It stores postings in SQLite for scopes with 256 or more documents. When ordered search fields change, it rebuilds that snapshot. The metadata cache is still read on each invocation. The older scorer used unordered floating-point accumulation. The new scorer sums in term order, so near-ties can change rank. See the earlier release measurements below for a **different** task that includes a read.

기존 한글 토큰화와 필드별 가중치를 유지했습니다. 범위 내 문서가 256개 이상이면 단어별 문서와 점수를 SQLite에 저장합니다. 검색 필드가 달라지면 해당 범위의 역색인을 다시 만듭니다. 매 호출마다 메타데이터는 계속 읽습니다. 점수를 일정한 단어 순서로 합산하도록 바꿔 근소한 차이로 순서가 달라질 수 있습니다.

In four of 600 paired searches the ordered shortlists differed. Aggregate Any@1 and Any@8 counts were unchanged. The SQLite cache used about 1.65 MB and 7.95 MB respectively for postings, in addition to metadata.

**Vector reuse.** On the 40 bilingual notes, both encoders produced identical rankings before and after the storage change. Across 12 warm repeats of the first Korean question per model, median CLI times for the file cache and SQLite were 42.19 and 49.63 ms for Gemma, 42.90 and 46.93 ms for Qwen. The cached path reused 40 document vectors and one query vector. SQLite consolidates this data but did not speed up this small vector test. This build used an exact scan in Rust.

600회 비교 중 4회에서 후보 순서나 구성이 달라졌지만 첫 번째와 상위 8개 적중 건수는 같았습니다. 한·영 문서 40개의 벡터 검색에서는 두 모델 모두 기존과 결과 순위가 같았습니다. 모델별로 첫 한국어 질문을 12번 반복했을 때 SQLite가 파일 캐시보다 중앙값 기준 약 4~7ms 느렸습니다. 이 빌드에서는 Rust로 모든 후보의 내적을 계산했습니다.

**Live omp pilot.** omp 19.6.1 used the configured DeepSeek V4.1 Flash Eco default (xhigh), with only the bash tool enabled and remote Decision off. Six synthetic code lookups on six small runbooks were run once in each mode, alternating the starting mode. Both arms used the same build, task and instructions apart from the flag. Success required both the exact final code and evidence in a tool response. Reported total tokens include cache reads across turns. Wall time covers process launch through final answer. Each median includes failures.

| Mode | Correct | Tool calls | Total tokens | Seconds |
|---|---:|---:|---:|---:|
| Staged | 5/6 | 3 | 7,442 | 8.64 |
| --focus | 6/6 | 1 | 3,475.5 | 7.97 |

실제 omp에서는 제목과 절 이름이 정확히 주어진 합성 질문 6개를 각각 두 번 실행했습니다. 모델은 DeepSeek V4.1 Flash Eco 기본 설정을 사용했고, 원격 판단은 껐습니다. 답과 근거를 모두 확인한 경우만 성공입니다. 토큰은 여러 턴의 캐시 입력을 포함한 합계이고 시간은 실행부터 최종 답변까지입니다. 이 표본으로 일반 질의나 대규모 위키의 에이전트 성능을 추정할 수 없습니다.

This pilot favors exact names. It does not measure agent performance on MuSiQue or the benefit of a remote decision model. With an enabled provider, a unique local match still skips the network. The remote single-document decision can save a tool call but adds latency on a cache miss.

**Reproduce.** Use the setup below with the old and new binaries. The last command makes live requests to the configured default provider, uses a shell tool and may incur charges. Use a disposable environment. The saved CSVs contain measurements only. The model alias is shortened to omit the gateway prefix.

아래 재현 환경에서 이전 빌드와 새 빌드를 준비합니다. 마지막 명령은 실제 모델에 요청하고 셸 도구를 사용하므로 별도 테스트 환경에서 실행합니다. 요금이 발생할 수 있습니다.

```sh
python bench/wiki_scale.py target/dev.jsonl target/release/okctx target/tokenizer.json target/speed.csv --compare target/okctx-before
python bench/omp_focus.py target/release/okctx target/omp.csv --live
```

### v0.4.0 release measurements · 이전 릴리스 측정값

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
python bench/compare_vectors.py "$HOME/.okctx/models" > target/vectors.csv
python bench/report.py target/vectors.csv
```

## Literal search design

[rich fixed-string matching in ripgrep](https://github.com/BurntSushi/ripgrep/releases/tag/16.0.0) works well as an optional prefilter. Repeated subprocess launches across batches can dominate large scoped searches. The Rust path reuses a [memchr finder](https://github.com/BurntSushi/memchr) for Hangul syllables, digits and spaces. Other text retains Unicode lowercasing.

[Zoekt](https://github.com/sourcegraph/zoekt) and [GitHub code search](https://github.blog/engineering/architecture-optimization/the-technology-behind-githubs-new-code-search/) illustrate inverted trigram and sparse gram indexes. [SQLite FTS5](https://www.sqlite.org/fts5.html#the_trigram_tokenizer) also offers a trigram tokenizer. For a small local cache we chose a fixed-size negative filter, similar in purpose to [data skipping indexes](https://clickhouse.com/docs/concepts/features/performance/skip-indexes/skipping-indexes). The original filter scanned signatures linearly. The current implementation groups them into hashed trigram postings. Collisions and long documents can force extra reads. Markdown remains the source for every returned match.

BM25 reads ordered packed document IDs and lengths from SQLite and maps postings using a dense array or a sparse map. This avoids per-query row decoding without changing scores. To replay on the [large QA fixture](bench/QA.md), run `python3 bench/local_search.py target/large /path/to/85b52c5/okctx /path/to/current/okctx target/local-search.csv` using release builds and rg 16.0.0 on PATH. Use Python 3.10+ without optimization so equality assertions run.

### Comparing grep backends

Use the [QA fixture](bench/QA.md) with its original flat Markdown files and three-line frontmatter. Build a release binary and put ripgrep 16.0.0 on PATH. Run `python3 bench/grep_compare.py target/large target/release/okctx target/grep-mac.csv --rounds 3`. On Windows use `python bench/grep_compare.py target/large target/release/okctx.exe target/grep-win.csv --rounds 2`. Optional `--cache` points to a dedicated large-fixture cache. The recorded Windows run reused one. The script primes both catalogs and filters before timing. Routine catalog checks can still occur during long runs.

The paired tests use the explicit backends from `10cced0` and randomize engine and case order within each round. The default selection changed after measurement. Case IDs 0–3 mean 한국, 서울, 이순신 and an absent ASCII string. At 10,215 documents they match 175, 102, 1 and 0 bodies respectively. Each timing includes process startup and piped output. The bounded comparison checks identical JSON rows including snippets. Full scan checks IDs and first body line numbers against one multithreaded-capable `rg -H -n -i -F` directory invocation. The script removes header matches and sorts the raw results outside the timer. This is a comparison of CLI workloads with different output formats, not an isolated matcher microbenchmark. The okctx adapter passes explicit paths and requests one thread per batch. The adapter timings do not represent standalone ripgrep throughput.

[Earlier Mac samples](bench/grep-mac.csv) · [Earlier Windows samples](bench/grep-win.csv)

### Native parallel reader

The [ripgrep parallel search loop](https://github.com/BurntSushi/ripgrep/blob/16.0.0/crates/core/main.rs) and [buffered searcher](https://github.com/BurntSushi/ripgrep/blob/16.0.0/crates/searcher/src/searcher/mod.rs) informed the implementation. okctx already has eligible paths from SQLite. A second directory walk would duplicate that work. The native reader uses [Rayon](https://github.com/rayon-rs/rayon) for ordered batches, a reusable string per task, buffered line reads and a memchr literal prefilter. The caller commits filter updates in SQLite. Each reader needs space for the frontmatter and the longest line it encounters. A very long single line can still require substantial memory.

Replay the native change with `python3 bench/grep_compare.py target/large target/release/okctx target/workers-mac.csv --before /path/to/050e7ee/okctx --rounds 3`. On Windows use .exe binaries, two rounds and a dedicated warm cache. Both binaries use the same catalog. The script replaces the rg adapter with the previous native binary, retaining independent standalone rg and warm indexed runs. It checks ordered snippets at both limits and compares all first body line numbers to standalone rg. Cases, order randomization and timing boundaries are as above. These are end-to-end CLI tests. No estimate of CPU or peak memory savings is implied.

### Unix file access

Use a release build of `a05de95` as the baseline and a second release build of the current checkout. Use the large fixture from [QA](bench/QA.md) on the native filesystem. Run twice per host.

```sh
python3 bench/grep_compare.py target/large target/release/okctx target/flat.csv --before /path/to/a05de95/okctx --rounds 5
python3 bench/grep_compare.py target/large target/release/okctx target/nested.csv --before /path/to/a05de95/okctx --rounds 5 --nested
```

The nested variant copies the 10,215 Markdown files into three levels of folders with 64 files per leaf, preserving sort order. The 128-document control stays flat. Timings include process startup and output capture after catalog warmup. Read the `before_all`, `rust_all` and `standalone` rows for full scans. The four phrases and five repetitions give 20 observations per cell. Runs interleave binaries and verify exact snippets and first matching lines. Linux used WSL2 x86-64 and ripgrep 14.1.0. macOS used Apple M1 and ripgrep 16.0.0. Filesystem caches were not flushed. The measurements combine the file reader change with the lower worker cap. They do not isolate the effect of each change or measure cold storage throughput.

Native search holds a bundle directory descriptor while scanning. Nested opens use [openat2](https://man7.org/linux/man-pages/man2/openat2.2.html) on Linux and O_NOFOLLOW_ANY on macOS. A component-by-component fallback checks each directory when the fast path is unavailable. Each open file is checked for regular-file type and reads are capped at its observed size. Run the query again after concurrent appends.

### Indexed grep replay

Use the same large [QA fixture](bench/QA.md) and release binaries. Run `python3 bench/trigram.py target/large /path/to/5e9b8e4/okctx target/release/okctx target/trigram.csv`. Windows used `--seed` with a copy of a metadata-only SQLite catalog for the exact same path. The two binaries receive separate caches. The first indexed query scans an already cataloged bundle. Its cost is recorded once per arm, always in baseline-first order, so filesystem warming can bias build times.

The script shuffles eight literal cases (한국, 서울, 이순신, 월드컵, 대한민국, Korea, 한국어 and a missing string) for five rounds. It alternates which release runs first and checks identical top-five JSON rows. Each timed invocation starts a new process and captures stdout and diagnostic stderr. Compare median and nearest-rank p95 for the 40 warm calls per arm within each host. Timings exclude answer generation. Linux ran inside WSL2. Sample sizes are small and warm timings include CLI startup.

The index stores hashed trigram bitmaps for 128–512 documents per segment. For each query okctx reads the requested bitmaps, intersects membership bits, resolves surviving IDs and checks live text. Short queries below three UTF-8 bytes skip the index. Recent additions stay in the per-document layout until packing. Removed IDs are unlinked transactionally. Empty segments are reclaimed. File events update the changed paths and BM25 terms, with the ordered lengths snapshot regenerated from SQLite. Body filters for new versions are built on the next indexed search.
