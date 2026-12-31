# okctx

[![CI](https://github.com/BAEM1N/okctx/actions/workflows/test.yml/badge.svg?branch=main)](https://github.com/BAEM1N/okctx/actions/workflows/test.yml)　[English](README.md)

## 소개

**okctx는 코딩 에이전트가 Markdown에서 필요한 근거를 찾아 읽도록 돕는 로컬 Rust CLI입니다.** 배포 직후 에이전트가 확인할 것은 실행 중인 빌드와 릴리스 태그가 일치하는지입니다. 위키가 수천 쪽이더라도 이 질문에는 체크리스트의 한 절이면 충분할 수 있습니다.

okctx는 검색 순위와 읽을 분량을 따로 제어합니다. 문서가 확실하면 한 절을 바로 열고, 후보가 비슷하면 근거를 더 읽을 수 있습니다. 기본 키워드 검색은 API 키, 모델 다운로드, 상주 서버 없이 실행됩니다.

- **지식 작성** — 프로젝트와 개인 위키에 [OKF Markdown](#내-프로젝트에-적용하기)을 저장합니다. 제목과 설명은 검색에 쓰이고 본문은 인용할 원문으로 남습니다.
- **근거 검색** — [검색 방식](#작동-방식)을 직접 선택하거나 로컬에서 질문에 따라 고릅니다.
- **에이전트 연결** — [두 줄의 지침](#코딩-에이전트-연결)으로 Codex나 Claude Code에서 사용할 수 있습니다.
- **평가** — [같은 질문으로 비교](#평가)해 정답 문서의 순위, 근거 전달 성공, 토큰과 시간을 함께 확인합니다.

[설치](#설치) · [공식 문서](https://baem1n.dev/okctx/ko/) · [GitHub Wiki](https://github.com/BAEM1N/okctx/wiki/Home-KO) · [릴리스](https://github.com/BAEM1N/okctx/releases)

## 사용할 기능 선택

> 에이전트에게 “okctx의 [SETUP.md](SETUP.md)를 읽고 설치를 도와줘. 추천값과 비용을 먼저 보여주고 필요한 것만 물어봐. 내가 확인한 뒤 적용해 줘.”

설치 후에는 `okctx agent setup --lang ko`로 인터뷰 지침을, `okctx setup --plan`으로 저장 전 추천안을 확인합니다. `okctx setup`에서 체크 상태를 보고 바꿀 번호만 쉼표로 구분해 입력합니다. Enter로 검토하고 마지막에 `y`로 적용합니다.

| 번호 | 선택 기능 | 동작 |
|---|---|---|
| 1 | 로컬 임베딩 | Gemma, Qwen 또는 둘 다 선택 |
| 2 | 원격 Decision | 검색어를 설정한 게이트웨이로 전달 |
| 3 | 인수인계 | 에이전트 지침에 시작 시 이어받기 추가 |
| 4 | 문서 점검 | 종료 전 변경된 출처, 끊긴 참조, 중복 확인 |
| 5 | 본문 검색 필터 | 대규모 위키의 반복 검색 가속. 첫 검색 시 생성 |

```sh
okctx setup --yes --embedding off --decision off --handoff on --review on
okctx init
okctx agent hook --lang ko
```

`init`은 가져올 문서를 미리 보여 줍니다. 검토한 파일만 `okctx init --from README.md --write`로 가져오세요. 생성된 두 줄의 지침은 AGENTS.md 또는 CLAUDE.md에 붙입니다. 선택을 변경하면 지침을 다시 생성하세요. [작업 시작과 종료](docs/Agents-KO.md)

## 작동 방식

Markdown이 원본입니다. SQLite에는 문서 메타데이터와 단어 빈도, 선택적으로 임베딩을 저장합니다. 일반 검색은 변경된 문서만 다시 색인합니다.

```mermaid
flowchart LR
  A["프로젝트 · 개인 위키"] --> B["로컬 SQLite 색인"]
  B --> C["후보 순위"]
  C --> D["제목과 목차"]
  D --> E["선택한 절"]
  C --> F["예산 내 본문"]
  F -->|근거 부족| G["다음 후보"]
```

| 질문의 단서 | 검색 방식 | 읽을 분량 |
| --- | --- | --- |
| 문서와 절 제목을 안다 | `context --focus` | 일치하는 절 |
| 제목이나 태그를 안다 | `--mode bm25` | 후보 ID와 제목 |
| 용어가 다르지만 의미가 비슷하다 | `--mode semantic` | 점수 차이에 따라 한 건 이상 |
| 파일명이나 서비스 식별자가 있다 | `--mode hybrid` | 키워드와 벡터를 결합한 후보 |
| 파일명이나 경로의 일부를 안다 | `find` | 문서 ID |
| 본문에 있는 정확한 문자열을 안다 | `grep` | 일치하는 줄 |

### 예시

소스 루트나 Windows ZIP을 푼 폴더에서 [지식 검색 순서](okf/search.md)를 찾아 ‘후보 선택’ 절만 읽어 봅니다.

```console
$ okctx search "지식 검색" --scope project --mode bm25 --compact
[["project:search.md","지식 검색 순서"]]

$ okctx outline project:search.md --json
[[1,1,"지식 검색 순서"],[2,2,"후보 선택"],[3,2,"근거 확인"]]

$ okctx read project:search.md 2
## 후보 선택

작업 대상과 동작을 나타내는 짧은 키워드를 검색한다. 결과가 없으면 단어를 줄인다.
```

### 질문에 따라 검색과 읽기 조절하기

최신 `main`에서 임베딩을 설치한 후 실행합니다. v0.4.0에는 이 옵션이 없습니다.

```console
$ okctx context "배포한 서비스가 제대로 동작하나요?" --scope project --mode adaptive --evidence auto --limit 3 --budget 4096 --explain
```

`adaptive`는 정확한 제목·태그에 BM25, 식별자에 하이브리드, 그 외 질문에 의미 검색을 씁니다. 모델을 쓸 수 없으면 경고 후 BM25로 돌아갑니다. 원격 판단 모델은 호출하지 않습니다.

`--evidence auto`는 의미 검색의 인접 점수가 0.04 이상 벌어지는 첫 지점에서 멈춥니다. 이 기준은 정답을 보장하지 않습니다. 근거가 부족하면 응답의 `next`를 `--offset`에 넣어 계속 읽으세요. 누락을 최소화하려면 `--evidence all`을 쓰고, HNSW를 건너뛰려면 `--exact`를 추가합니다. [검색 기준](docs/Search-KO.md) · [예산과 이어 읽기](docs/Context-KO.md)

반복 검색은 `okctx context - --stream --mode semantic --scope project --decision off`에 JSON 문자열을 한 줄씩 보냅니다. M1에서 매번 실행할 때의 중앙값은 775ms, 세션을 재사용한 후속 질의는 145ms였습니다. 첫 요청은 749ms였습니다. 연결된 근거는 `--evidence all --follow-links 1`로 읽습니다. `--mode cascade`는 기본 검색 개수에서 BM25 후보 최대 32개만 임베딩합니다.

## 평가

### Rust 개발 작업 이어받기

okctx 소스의 일부를 가린 뒤 omp와 DeepSeek V4.1 Flash Eco로 수정안을 고르게 했습니다. 후보마다 Rust 회귀 테스트를 컴파일해 실행했습니다. 단계적 읽기는 인수인계에서 연결된 규칙 문서를 찾아 해당 절만 전달했습니다.

| 전달한 맥락 | 테스트 통과 | 모델 총 토큰 | 조회 시간 중앙값 | 조회 + 생성 중앙값 |
|---|---:|---:|---:|---:|
| 코드만 | 3/4 | 4,834 | 0.01ms 미만 | 7.06초 |
| 전체 문서 | 4/4 | 19,719 | 6.59ms | 5.92초 |
| 인수인계 → 관련 절 | 4/4 | 4,487 | 188.94ms | 4.37초 |

단계적 읽기는 CLI를 네 번 호출해 로컬 조회가 길어졌고, 전체 문서 전달 대비 모델 총 토큰은 77.2% 줄었습니다. 탐색 절차를 고정한 네 과제의 예비 실험입니다. [실험 방법](bench/QA.md) · [측정 12건](bench/dev-tasks.csv)

### 한국어 위키백과 검색

KorQuAD 개발 세트에서 문서별 한 질문씩 총 140문항을 뽑았습니다. 같은 문단 964개에 Ko-StrategyQA 문서 9,251개를 추가했습니다. 각 쌍은 **Hit@1 / Hit@3 건수**입니다. 마지막 두 열은 10,215개 문서에서 측정한 중앙값입니다.

| 검색 방식 | 964개 | 10,215개 | 본문 토큰 | ms |
|---|---:|---:|---:|---:|
| BM25 (words) | 60 / 70 | 51 / 65 | 774.5 | 39.44 |
| BM25 (Kiwi) | 95 / 112 | 84 / 104 | 914 | 66.93 |
| SQLite FTS5 trigram | 79 / 101 | 74 / 94 | 896.5 | 1.43 |
| okctx BM25 | 96 / 115 | 84 / 107 | 928 | 1.76 |
| Semantic (HNSW) | 103 / 120 | 96 / 114 | 1012.5 | 174.29 |
| Semantic (exact) | 103 / 120 | 97 / 115 | 1012.5 | 296.25 |
| Hybrid | 107 / 122 | 103 / 118 | 972 | 176.68 |
| Hybrid RRF | 104 / 123 | 99 / 116 | 955 | 181.19 |
| Cascade | 105 / 122 | 99 / 117 | 983.5 | 143.93 |
| Adaptive | 103 / 120 | 96 / 114 | 1012.5 | 185.22 |
| Adaptive + auto | 103 / 120 | 96 / 114 | 550 | 186.22 |

처음 세 행은 Windows 프로세스 내부에서, okctx는 Mac에서 CLI 세션을 유지해 측정했습니다. 적중 건수는 전체 방식에서, 시간은 같은 환경 안에서 비교하세요. 시간은 후보 검색까지이며 auto만 본문 읽기를 포함합니다. 토큰은 최대 세 본문을 Qwen 토크나이저로 셌습니다. auto는 실제 전달된 근거를 기준으로 집계했습니다. 이 질문에서 adaptive는 모두 의미 검색을 선택했습니다.

### 답변 정확도

964개 문단에서 이 중 24문항을 omp와 DeepSeek V4.1 Flash Eco로 풀었습니다. 정답과 정확히 일치한 답은 검색 없이 7건, BM25와 cascade가 각각 18건이었습니다. adaptive에서 세 본문을 전달할 때와 비교해 auto는 모델 총 토큰을 40,931개에서 30,738개로 줄였습니다. 정답은 17건에서 16건으로 줄었고 생성 시간 중앙값은 5.47초에서 7.93초로 늘었습니다. 별도 실행한 소규모 실험입니다.

[답변 192건 채점과 Jev 라우팅·MuSiQue 결과](bench/QA.md) · [측정값](bench/qa/) · [오프라인 집계](bench/qa_report.py)

### 메모 40개를 이용한 통제 실험

한·영 메모 40개에 자연어 질문 40개와 짧은 검색어 40개를 사용했습니다. 각 방식은 같은 CLI에서 요청 한 번으로 후보를 최대 3개 검색하고 본문을 반환합니다. **근거 전달**은 정답 문서의 원문이 첫 응답에 담긴 횟수입니다.

| 검색 / 전달 방식 | Hit@1 | Hit@3 | 근거 전달 | 토큰 p50 | ms p50 | ms p95 |
|---|---:|---:|---:|---:|---:|---:|
| Naive RAG · dense | 74 | 80 | 80 | 101.5 | 65.88 | 87.58 |
| BM25 | 38 | 47 | 47 | 58 | 53.30 | 110.55 |
| Hybrid | 55 | 74 | 74 | 100 | 70.03 | 98.31 |
| okctx · first | 74 | 80 | 74 | 45.5 | 69.60 | 109.17 |
| **okctx · auto** | 74 | 80 | 80 | 54 | 68.06 | 115.13 |
| okctx · all | 74 | 80 | 80 | 101.5 | 69.50 | 106.91 |

**80개 응답의 합계**로 보면, 읽을 분량을 자동 조절했을 때 5,333토큰을 썼습니다. 같은 순위의 후보를 모두 열었을 때는 8,393토큰이었습니다. 자동 조절은 **36.5%** 적은 토큰으로 80건의 근거를 전달했습니다. 첫 문서만 열면 74건이었습니다.

앞의 세 방식은 검색한 본문을 모두 보냅니다. 마지막 세 방식은 `--mode adaptive`에서 본문 개수만 달리했습니다. 80개 중 80개가 의미 검색으로 분류됐습니다. 자동 조절의 p95는 벡터 검색보다 27.55ms 길었습니다. 이 표본에서 확인한 이점은 토큰 절감입니다.

시간은 Windows에서 임베딩을 미리 계산한 뒤 프로세스 시작부터 파일 읽기와 JSON 반환까지 측정했습니다. 토큰은 실제 표준 출력을 Qwen 토크나이저로 센 값입니다. p50은 중앙값, p95는 95백분위수입니다. 빈 응답도 포함했습니다. 최초 임베딩, 이어 읽기와 모델의 답변 생성은 제외했습니다. [실험 방법](RELATED.md) · [480건의 원본](bench/evidence.csv) · [검증 코드](bench/evidence_report.py)

### 에이전트 실행 시간

문서명과 절 제목을 알고 있으면 `okctx context "지식 검색 순서 후보 선택" --scope project --focus --decision off`로 해당 절을 바로 읽습니다. omp와 DeepSeek V4.1 Flash Eco로 합성 질문 6개를 실행했을 때 도구 호출 중앙값은 3회에서 1회, 전체 토큰은 7,442개에서 3,475.5개, 완료 시간은 8.64초에서 7.97초로 줄었습니다. 제목과 절이 명확한 소규모 실험입니다. [측정 조건과 실험 코드](RELATED.md)

## 로컬 검색 지연 시간

### Trigram 역색인과 변경 감지

반복 검색은 `--engine indexed`로 켭니다. SQLite에서 검색어와 관련된 비트맵을 교차해 후보를 찾고 실제 본문에서 일치 줄을 확인합니다. 기존 필터는 처음 사용할 때 자동으로 변환합니다.

```sh
okctx grep "배포 확인" --engine indexed --explain
okctx watch --once
okctx watch --scope project
```

`--once`는 파일 크기와 수정 시각을 한 번 대조합니다. 마지막 명령은 현재 터미널에서 편집·추가·이름 변경·삭제를 감지합니다. 다른 터미널에서 검색하세요. 변경된 본문 필터는 다음 색인 검색에서 만듭니다. [사용법](docs/Search-KO.md)

10,215개 문서에서 기존 문서별 필터(`5e9b8e4`)와 비교했습니다. 단위는 ms이며 낮을수록 빠릅니다.

| 환경 | 중앙값 | 시간 단축 | p95 | 첫 색인 | 원본 |
|---|---:|---:|---:|---:|---|
| Linux (WSL2) | 10.12 → 4.17 | 58.8% | 12.18 → 6.00 | 296 → 240 | [CSV](bench/trigram-linux.csv) |
| macOS (M1) | 14.47 → 8.16 | 43.6% | 15.48 → 9.60 | 224 → 259 | [CSV](bench/trigram-mac.csv) |
| Windows x64 | 59.32 → 54.65 | 7.9% | 73.15 → 69.92 | 1,018 → 1,303 | [CSV](bench/trigram-win.csv) |

검색어 8개를 5회씩 교대로 실행했습니다. 40쌍의 상위 5건 결과가 각 환경에서 일치했습니다. 첫 색인은 메타데이터가 준비된 상태에서 한 번씩 측정했고, Mac과 Windows에서 비용이 늘었습니다. [측정 조건과 재현](RELATED.md#indexed-grep-replay)

### 이전 SQLite 최적화 실험

아래는 병렬 처리 도입 전의 SQLite 및 본문 검색 개선 실험입니다. 최신 비교는 다음 표를 참고하세요.

Apple M1에서 KorQuAD 위키 문서 10,215개로 이전 버전(`85b52c5`)과 비교한 중앙값입니다. BM25는 준비된 스트림에서 질문 140개를 교대로 실행했고, grep은 검색어 8개를 두 번씩 새 프로세스로 실행했습니다. BM25 상위 8개 결과와 grep 상위 5개 결과가 각각 일치했습니다.

| 검색 | 이전 | 개선 후 | 필터 재사용 |
|---|---:|---:|---:|
| SQLite BM25 | 1.703 ms | 0.729 ms | — |
| 본문 grep | 68.57 ms | 15.93 ms | 14.79 ms |

필터 최초 생성에는 기존 색인에서 480 ms가 들었습니다. grep 최대 시간은 개선 후 302 ms, 필터 재사용 15.8 ms였습니다. 단일 기기의 검색 측정이며 에이전트 답변 생성은 제외했습니다. [측정값](bench/local-search.csv) · [재현 스크립트](bench/local_search.py) · [데이터 구성](bench/QA.md)

### 내장 Rust 검색과 ripgrep

내장 검색은 마크다운을 한 줄씩 읽고 첫 일치에서 멈춥니다. 소수의 결과를 요청하면 최대 32개 경로를 먼저 확인하고 필요할 때만 병렬로 읽습니다. 경로 순서를 유지합니다. 아래 첫 비교는 병렬 검색을 도입한 시점의 결과입니다. 직렬 실행은 `okctx grep "배포" --threads 1 --explain`으로 확인할 수 있습니다.

**상위 5건 요청 시 중앙값(ms)**. 이전 버전은 `050e7ee`, 색인은 필터를 미리 만든 경우입니다.

| 환경 | 문서 수 | 검색어 | 이전 | 현재 | 색인 |
|---|---:|---|---:|---:|---:|
| Mac M1 | 128 | 전체 | 8.55 | 8.20 | 6.70 |
| Mac M1 | 10,215 | 한국 · 서울 | 8.93 | 9.20 | 14.91 |
| Mac M1 | 10,215 | 희소 · 미일치 | 239.69 | 99.42 | 14.50 |
| Windows x64 | 128 | 전체 | 176.96 | 127.13 | 79.97 |
| Windows x64 | 10,215 | 한국 · 서울 | 101.67 | 116.77 | 124.20 |
| Windows x64 | 10,215 | 희소 · 미일치 | 8,873.59 | 2,597.64 | 88.54 |

| 전체 검색 (10,215개) | 이전 | 현재 | 단독 ripgrep |
|---|---:|---:|---:|
| Mac M1 | 178.42 ms | 99.00 ms | 100.65 ms |
| Windows x64 | 8,203.07 ms | 2,049.00 ms | 1,089.64 ms |

흔한 단어의 첫 5건은 두 기기에서 모두 조금 느려졌습니다. Windows 전체 검색은 변경 후 1.70~2.75초로 측정 회차에 따라 달랐습니다. 전체 검색은 Mac에서 비슷했고 Windows에서 단독 ripgrep이 더 빨랐습니다. 단독 실행은 OKF 검증과 JSON 발췌 생성을 생략합니다. `--engine rg`는 허용된 경로를 묶어서 호출하므로 단독 실행과 비용이 다릅니다. [기존 연동 비교와 재현 방법](RELATED.md#comparing-grep-backends)

같은 KorQuAD·Ko-StrategyQA 위키에서 한국, 서울, 이순신, 미일치 문자열을 Mac 3회, Windows 2회씩 실행했습니다. 새 프로세스의 출력 수집까지 측정했습니다. 전후 발췌와 문서별 첫 일치 줄을 대조했습니다. 표본이 작으므로 같은 기기 내 비교용입니다. [Mac CSV](bench/workers-mac.csv) · [Windows CSV](bench/workers-win.csv) · [ripgrep 16.0.0](https://github.com/BurntSushi/ripgrep/releases/tag/16.0.0) · [Python](bench/grep_compare.py)

### Linux와 macOS의 파일 읽기 최적화

10,215개 문서를 한 폴더와 세 단계 하위 폴더에 각각 배치했습니다. 파일을 번들 디렉터리 기준으로 열고, 파일 크기를 활용해 불필요한 읽기를 줄였습니다. 기본 스레드 상한도 8개에서 4개로 낮췄습니다. 아래는 직전 버전(`a05de95`)과 비교한 전체 검색 중앙값(ms)입니다.

| 환경 | 폴더 깊이 | 이전 | 현재 | 단독 rg | 시간 단축 | 원본 |
|---|---:|---:|---:|---:|---:|---|
| Linux (WSL2) | 0 | 31.86 | 28.90 | 13.99 | 9.3% | [CSV](bench/unix-linux.csv) |
| Linux (WSL2) | 3 | 38.27 | 29.51 | 13.93 | 22.9% | [CSV](bench/nested-linux.csv) |
| macOS (M1) | 0 | 98.85 | 72.68 | 100.68 | 26.5% | [CSV](bench/unix-mac.csv) |
| macOS (M1) | 3 | 98.86 | 77.05 | 107.77 | 22.1% | [CSV](bench/nested-mac.csv) |

검색어 4개를 5회씩 실행해 결과와 순서를 대조했습니다. Linux는 WSL2 내부 파일시스템과 rg 14.1, Mac은 rg 16.0을 썼습니다. 단독 rg는 OKF 검증과 JSON 발췌를 생략합니다. 같은 장비에서 변경 전후를 비교하세요. [재현 방법](RELATED.md#unix-file-access)

## 위키 크기별 비교

![문서가 3,593개에서 17,629개로 늘었을 때 SQLite 역색인 도입 전후의 BM25 검색 시간, 후보 응답 토큰과 상위 8개 근거 적중 수](bench/wiki-ko.svg)

차트는 SQLite 역색인을 처음 도입한 두 빌드의 비교입니다. 문서가 4.9배로 늘어도 후보 목록의 중앙값은 **124토큰**이었습니다. 17,629쪽에서 검색 시간은 **405.73ms → 134.28ms**로 줄었고, 300문항 중 252개에서 상위 8개에 근거 문서가 포함됐습니다. 본문 읽기와 모델 추론은 제외했습니다. [측정 데이터](bench/speed.csv)

별도 Windows 실험에서 SQLite 읽기 경로를 최적화한 뒤 17,629개 문서의 검색 중앙값은 **62.60 → 59.28ms**, 프로세스별 최대 작업 집합의 중앙값은 **11,592 → 10,430KiB**였습니다. 300문항의 후보 순서는 모두 같았습니다. [측정 데이터](bench/system.csv)

## 코딩 에이전트 연결

`okctx agent hook --lang ko`를 실행하고 출력된 두 줄을 `AGENTS.md` 또는 `CLAUDE.md` 끝에 붙이세요. CLI가 기존 지침 파일을 직접 수정하지는 않습니다.

기본 검색은 프로젝트와 개인 폴더를 함께 봅니다. 프로젝트만 검색하려면 `--scope project`를 사용하세요. 한국어 키워드는 BM25로 검색하고, 본문에 있는 정확한 문구는 `okctx grep`으로 찾습니다. 기본값은 내장 Rust 검색입니다. [ripgrep](https://github.com/BurntSushi/ripgrep)은 `--engine rg`로 선택합니다.

## 설치

현재 릴리스 설치법은 아래와 같습니다. 적응형 검색을 쓰려면 `main` 소스에서 [Windows](INSTALL.ko.md) 또는 [macOS·Linux](INSTALL.ko.md) 설치 스크립트를 실행하고 Gemma를 선택하세요.

### Windows x64

[Windows ZIP](https://github.com/BAEM1N/okctx/releases/latest/download/okctx-win-x64.zip)과 [SHA256SUMS](https://github.com/BAEM1N/okctx/releases/latest/download/SHA256SUMS)를 내려받으세요. 체크섬을 확인한 뒤 압축을 모두 풀고 해당 폴더에서 PowerShell을 엽니다.

```powershell
./install.ps1 -Yes -Embedding off -Decision off
$env:Path = "$HOME\.cargo\bin;$env:Path"
okctx --version
```

### macOS와 Linux

Git, Rust stable, C/C++ 빌드 도구, CMake를 준비하세요. 운영체제별 준비물은 [설치 가이드](INSTALL.ko.md)에 정리했습니다. 아래 명령은 v0.4.0 소스에서 키워드 검색용 CLI를 빌드합니다.

```sh
git clone --depth 1 --branch v0.4.0 https://github.com/BAEM1N/okctx.git
cd okctx
OKCTX_SKIP_RUNTIME=1 sh install.sh --yes --embedding off --decision off
export PATH="$HOME/.local/bin:$PATH"
okctx --version
```

> **macOS v0.4.0** — [CI](https://github.com/BAEM1N/okctx/actions/runs/52106310824)에서 기본 기능 테스트는 통과했지만 Core ML로 Gemma를 실행할 때 오류가 발생했습니다. 해당 태그에서는 BM25를 권장합니다. 최신 소스의 CPU 실행 경로는 macOS 26.5.2 arm64에서 Gemma 검색을 통과했습니다.

## 내 프로젝트에 적용하기

저장소 루트에 [OKF v0.3](https://github.com/open-knowledge-format/open-knowledge-format/blob/main/SPEC.md) 문서를 담을 `okf/` 폴더를 만들고 아래 예제를 `okf/rollback.md`로 저장하세요.

```markdown
---
type: "Playbook"
title: "이전 버전으로 롤백"
description: "배포 실패 후 정상 동작하던 이전 빌드로 복구하는 절차"
tags: ["롤백", "배포"]
---

# 이전 버전으로 롤백

## 시작 전 확인

이전 배포 이미지를 사용할 수 있는지, 데이터베이스 마이그레이션을 되돌릴 수 있는지 확인한다.
```

```sh
okctx context 롤백 --scope project --decision off --refresh
okctx context project:rollback.md --section 2 --budget 500
```

기본 예산은 JSON 응답의 UTF-8 바이트 수입니다. 토큰 수를 기준으로 제한하려면 `--tokenizer`에 로컬 토크나이저 경로를 지정하세요. 응답에 `next`가 있으면 같은 명령에 `--offset`과 해당 값을 붙여 이어 읽습니다. 자세한 동작은 [컨텍스트 예산](https://baem1n.dev/okctx/ko/context.html)을 참고하세요.

## 문서

| 하려는 일 | 가이드 |
| --- | --- |
| Codex 또는 Claude Code 설정 | [에이전트 연결](https://baem1n.dev/okctx/ko/agents.html) |
| 메모를 지식으로 저장하거나 기존 문서 개정 | [지식 작성과 개정](https://baem1n.dev/okctx/ko/authoring.html) |
| 명령어, 설정과 캐시 경로 확인 | [명령어 참조](https://baem1n.dev/okctx/ko/cli.html) |
| 누락된 링크, 중복 문서, 검색 오류 점검 | [문제 해결](https://baem1n.dev/okctx/ko/troubleshooting.html) |
| 검색 실험 재현 | [관련 프로젝트와 벤치마크](RELATED.md) |

## 기여하기

빌드와 테스트 방법은 [기여 가이드](CONTRIBUTING.md)를 참고하세요. 버그와 기능 제안은 [GitHub Issues](https://github.com/BAEM1N/okctx/issues)에 남겨주세요.

## 라이선스

[MIT](LICENSE) 라이선스로 배포합니다. 모델과 [외부 구성 요소](THIRD_PARTY.md)에는 각각의 라이선스가 적용됩니다.
