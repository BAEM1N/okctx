# okctx

[![CI](https://github.com/BAEM1N/okctx/actions/workflows/test.yml/badge.svg?branch=main)](https://github.com/BAEM1N/okctx/actions/workflows/test.yml)　[English](README.md)

## 소개

배포가 끝난 뒤 에이전트가 확인해야 할 것은 실행 중인 빌드와 릴리스 태그가 일치하는지입니다. 위키에 릴리스 절차가 수백 개라면, 어느 문서의 어느 절을 읽어야 할까요?

**okctx는 Markdown 위키에서 필요한 근거를 단계적으로 찾아 읽는 Rust CLI입니다.** 프로젝트와 개인 위키를 함께 검색하고, 에이전트가 문서 ID와 절 번호로 원문을 요청할 수 있습니다. 기본 키워드 검색은 API 키, 모델, 상주 서버 없이 로컬에서 실행됩니다.

[설치](#설치) · [에이전트 연결](#코딩-에이전트-연결) · [평가 결과](#검색-기법-비교) · [공식 문서](https://baem1n.dev/okctx/ko/) · [GitHub Wiki](https://github.com/BAEM1N/okctx/wiki/Home-KO) · [릴리스](https://github.com/BAEM1N/okctx/releases)

## 작동 방식

에이전트는 질문에 필요한 정보가 어디까지인지 판단하고 다음 단계로 넘어갑니다. 문서 ID와 절 번호를 알고 있으면 곧바로 `read`를 실행할 수 있습니다.

| 에이전트의 질문 | 명령 | 반환 내용 |
| --- | --- | --- |
| 어떤 문서가 관련 있나? | `search --compact` | 문서 ID와 제목 |
| 어느 절을 읽어야 하나? | `outline --json` | 절 번호, 제목 깊이, 제목 |
| 실제 지침은 무엇인가? | `read` | 선택한 절의 원문 |
| 응답이 예산을 넘으면? | `context --budget` | 예산 내의 응답과 필요한 경우 다음 위치 |

Markdown이 원본입니다. SQLite에는 메타데이터와 단어 빈도, 선택적으로 임베딩을 저장합니다. 일반 검색은 변경된 문서만 다시 색인합니다. 제목과 설명에 없는 오류 메시지나 설정값은 `okctx grep`으로 본문에서 찾습니다.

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

## 검색 기법 비교

한국어와 영어 메모 40개에 질문 80개를 던졌습니다. **어떤 문서를 찾았는지**와 **어떤 본문을 에이전트에게 보냈는지**를 구분했습니다. 네 행 모두 okctx로 실행했으며, Naive RAG는 답변 생성 전의 벡터 검색 단계만 측정했습니다.

| 방식 | 1위 적중 | 상위 3개 적중 | 근거 전달 | 응답 토큰 | 검색 시간(ms) |
| --- | ---: | ---: | ---: | ---: | ---: |
| Naive RAG · 벡터 검색 | 74 | 80 | 80 | 72.5 | 58.41 |
| BM25 | 38 | 47 | 47 | 37.5 | 48.71 |
| 하이브리드 검색 | 55 | 74 | 74 | 71 | 60.60 |
| okctx · 하이브리드 후 1개 열기 | 55 | 74 | 55 | 60.5 | 60.60 |

**자연어 질문에서는 벡터 검색이 40건 중 34건을 1위로 찾았습니다.** 하이브리드는 17건, BM25는 5건이었습니다. 짧은 검색어에서는 각각 40건, 38건, 33건이었습니다. 이 실험에서는 벡터 검색으로 시작하는 편이 유리했습니다.

앞의 세 방식은 본문을 최대 3개 전달합니다. 마지막 행은 동일한 하이브리드 검색 결과에서 ID와 제목 목록을 보내고 1위 본문만 엽니다. 토큰 중앙값은 71개에서 60.5개로 줄었지만, 정답 문서가 2~3위인 19건은 본문을 더 열어야 했습니다.

토큰은 전달할 JSON의 추정치이고 시간은 캐시가 준비된 CLI 검색의 중앙값입니다. 본문 읽기, 최초 임베딩과 답변 생성은 제외했습니다. [측정 조건](RELATED.md) · [문항별 결과](bench/methods.csv)

## 위키 크기별 비교

![문서가 3,593개에서 17,629개로 늘었을 때 SQLite 역색인 도입 전후의 BM25 검색 시간, 후보 응답 토큰과 상위 8개 근거 적중 수](bench/wiki-ko.svg)

차트는 SQLite 역색인을 처음 도입한 두 빌드의 비교입니다. 문서가 4.9배로 늘어도 후보 목록의 중앙값은 **124토큰**이었습니다. 17,629쪽에서 검색 시간은 **405.73ms → 134.28ms**로 줄었고, 300문항 중 252개에서 상위 8개에 근거 문서가 포함됐습니다. 본문 읽기와 모델 추론은 제외했습니다. [측정 데이터](bench/speed.csv)

별도 Windows 실험에서 SQLite 읽기 경로를 최적화한 뒤 17,629개 문서의 검색 중앙값은 **62.60 → 59.28ms**, 프로세스별 최대 작업 집합의 중앙값은 **11,592 → 10,430KiB**였습니다. 300문항의 후보 순서는 모두 같았습니다. [측정 데이터](bench/system.csv)

### 전수 검색과 근사 검색

임베딩을 설치한 최신 소스 빌드에서는 문서 512개부터 HNSW로 후보를 좁히고 원본 벡터로 다시 채점할 수 있습니다. 누락 여부를 확인할 때는 `okctx search 배포 --mode hybrid --exact --explain`을 실행하세요. 모든 벡터를 비교하고 `vector exact=N`으로 비교 건수를 표시합니다. [검색 기준](docs/Search-KO.md)

### 에이전트 실행 시간

문서명과 절 제목을 알고 있으면 `okctx context "지식 검색 순서 후보 선택" --scope project --focus --decision off`로 해당 절을 바로 읽습니다. omp와 DeepSeek V4.1 Flash Eco로 합성 질문 6개를 실행했을 때 도구 호출 중앙값은 3회에서 1회, 전체 토큰은 7,442개에서 3,475.5개, 완료 시간은 8.64초에서 7.97초로 줄었습니다. 제목과 절이 명확한 소규모 실험입니다. [측정 조건과 실험 코드](RELATED.md)

<details>
<summary>v0.4.0 검색부터 본문 반환까지의 비교</summary>

같은 MuSiQue 영어 질문 300개로 **검색 요청부터 본문 반환까지** 측정했습니다. 에이전트의 도구 호출 순서를 고정했고, 실패한 시도도 포함했습니다. 적중은 응답에 정답 근거 문단이 하나 이상 들어간 문항 수입니다.

| 도구 사용 방식 | 3,593쪽 적중 | 토큰 | 시간(ms) | 17,629쪽 적중 | 토큰 | 시간(ms) |
|---|---:|---:|---:|---:|---:|---:|
| rg + read | 13 | 265 | 66.41 | 2 | 253 | 69.59 |
| FTS5 + read | 187 | 229 | 33.59 | 172 | 221.5 | 38.19 |
| okctx + read | 203 | 219 | 131.47 | 194 | 222.5 | 433 |
| FTS5 문단 1개 | 193 | 100 | 1.75 | 186 | 102 | 5.59 |
| FTS5 문단 8개 | 270 | 969 | 2.16 | 265 | 940.5 | 6.14 |

**후보 목록과 실제로 읽는 양은 다릅니다.** okctx의 후보 목록은 두 위키에서 모두 중앙값 124토큰이었습니다. 첫 문서까지 읽으면 각각 219토큰과 222.5토큰이 들었습니다.

큰 위키에서 okctx와 FTS5 본문 검색이 같은 근거 문서를 연 **144문항**을 따로 비교했습니다. 중앙값은 okctx가 **213.5토큰·420.13ms**, FTS5가 **210.5토큰·37.02ms**였습니다. 필요한 모든 근거 문단을 찾은 질문은 전체 300개 중 okctx가 1개, FTS5 문단 8개 방식이 31개였습니다.

표의 첫 세 방식은 최대 8개 후보를 검색한 뒤 첫 문서를 `okctx read`로 엽니다. 아래 두 방식은 문단을 바로 반환합니다. 시간과 응답 토큰은 중앙값입니다. SQLite FTS5는 메모리에서 실행했고 CLI는 프로세스 시작 시간을 포함했습니다. 모델의 판단 시간, 대화 전체 토큰, 최종 답변 정확도는 측정하지 않았습니다. [상세 결과와 재현 방법](RELATED.md)

</details>

<details>
<summary>한국어·영어 키워드 검색과 CPU 임베딩 비교</summary>

한국어 20개와 영어 20개로 구성한 자체 합성 문서 모음에서 검색했습니다. 각 칸은 유형별 질의 40개 중 **정답 문서가 첫 번째로 나온 횟수(Hit@1)**입니다.

| 키워드 검색 | 설명에서 발췌한 구절 | 짧은 검색어 | 자연어 질문 |
|---|---:|---:|---:|
| okctx BM25 | 40 | 33 | 5 |
| QMD search | 40 | 12 | 0 |
| okf-tools keyword | 40 | 10 | 0 |
| ripgrep 고정 문자열 | 40 | 0 | 0 |

예를 들어 okctx BM25는 ‘배포후상태점검’으로 ‘서비스 배포 검증’을 찾았습니다. 같은 내용을 일상적인 말로 물으면 키워드가 겹치지 않아 놓치기 쉽습니다.

**CPU 임베딩 단독 평가**에서 같은 자연어 질문 40개에 대한 첫 번째 정답 수는 EmbeddingGemma 2가 **34개**, Qwen3-Embedding-0.6B가 **19개**였습니다. 제목과 설명을 벡터로 변환해 코사인 유사도순으로 정렬했습니다.

도구별 색인 필드와 토큰화 방식이 다르고 ripgrep은 경로순으로 정렬했습니다. 이 소규모 실험은 검색 정확도만 측정했습니다. [언어별 결과와 재현 방법](RELATED.md) · [데이터와 실행 코드](https://github.com/BAEM1N/okctx/tree/main/bench)

</details>

## 설치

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

## 코딩 에이전트 연결

`okctx agent hook --lang ko`를 실행하고 출력된 두 줄을 `AGENTS.md` 또는 `CLAUDE.md` 끝에 붙이세요. CLI가 기존 지침 파일을 직접 수정하지는 않습니다.

기본 검색은 프로젝트와 개인 폴더를 함께 봅니다. 프로젝트만 검색하려면 `--scope project`를 사용하세요. 한국어 키워드는 BM25로 검색하고, 본문에 있는 정확한 문구는 `okctx grep`으로 찾습니다. [ripgrep](https://github.com/BurntSushi/ripgrep)이 없으면 내장 검색을 사용합니다.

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
