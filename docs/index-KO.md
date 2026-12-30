# okctx란?

[English](index.md)

**okctx는 코딩 에이전트가 Markdown 문서에서 필요한 근거만 골라 읽도록 돕는 Rust 명령줄 도구입니다.** 프로젝트의 지식과 개인 메모를 함께 찾을 수 있습니다. 기본 검색에는 모델, API 키, 상주 서버가 필요 없습니다.

[설치하기](Start-KO.md) · [에이전트 연결하기](Agents-KO.md) · [명령어 참조](CLI-KO.md)

## 질문에서 근거까지

이미 작성해 둔 문서가 있다면 [일반 Markdown 조회](Markdown-KO.md)부터 시작한다. 실제 도입 효과는 [벤치마크 읽기](Benchmarks-KO.md)에서 확인한다.

배포 체크리스트에 수십 가지 절차가 있다고 가정해 봅시다. 에이전트에게 필요한 정보는 지금 실행 중인 빌드를 확인하는 방법 한 가지입니다. 문서 전체를 대화에 넣으면 관련 없는 절차까지 읽게 됩니다.

1. **문서 찾기** — 제목, 태그, 설명을 검색해서 후보 ID를 얻습니다.
2. **절 고르기** — 후보 문서 하나의 목차를 확인합니다.
3. **답변 검증하기** — 필요한 절만 읽고 출처와 함께 답합니다.

설치 후 소스 루트 또는 Windows ZIP을 푼 폴더에서 다음 예제를 실행해 보세요.

```console
$ okctx context deploy --scope project --mode bm25
{"kind":"search","rows":[["project:release.md","Verify a release"]]}

$ okctx context project:release.md
{"kind":"outline","rows":[[1,1,"Verify a release"],[2,2,"Check the version"],[3,2,"Check service health"]]}

$ okctx read project:release.md 2
## Check the version

Compare the running build ID with the release tag. If they differ, pause the rollout.
```

실행 중인 빌드 ID와 릴리스 태그가 다르면 배포를 일시 중지하라는 근거를 찾았습니다. 문서와 절 번호를 이미 안다면 마지막 명령부터 실행하세요. 응답 길이를 제한하려면 [출력 예산](Context-KO.md)을 참고하세요.

## 지식은 어디에 저장되나요?

각 주제를 Open Knowledge Format v0.3 규칙에 따라 YAML 헤더가 있는 Markdown 파일로 관리합니다. 파일 경로가 바뀌면 문서 ID도 바뀝니다. 색인은 원본 파일에서 다시 만들 수 있습니다.

```text
my-project/
├── AGENTS.md
└── okf/
    ├── release.md          project:release.md
    └── ops/
        └── restore.md      project:ops/restore.md
```

`$HOME/.okf`의 개인 메모에는 `global:`이 붙습니다. 비공개 자료에는 `--scope project --decision off`를 사용하고 `--mode remote`, `--evidence jev`, `--evidence gated`를 생략하세요.

## 목적에 맞는 가이드

| 하려는 일 | 읽을 문서 |
|---|---|
| 기존 프로젝트에 적용하기 | [설치](Start-KO.md)와 [에이전트 연결](Agents-KO.md) |
| MCP 도구 또는 질문별 참조 안내 설정하기 | [Codex와 Claude Code 연동](Integrations-KO.md) |
| 검증한 해결 방법을 팀 지식으로 남기기 | [문서 작성과 개정](Capture-KO.md) |
| 표현이 다른 질문도 찾기 | [검색과 CPU 모델](Search-KO.md) |
| 외부에 전송되는 정보 확인하기 | [Decision 라우팅](Decision-KO.md) |
| 근거가 부족하거나 검색에 실패한 경우 | [출처 검토](Evidence-KO.md)와 [문제 해결](Audit-KO.md) |

## 자주 묻는 질문

### 오프라인에서도 쓸 수 있나요?

네. 설치 후 BM25와 본문 검색, 절 읽기, 내장 에이전트 지침은 로컬에서 동작합니다. 임베딩에는 모델 파일이 필요합니다. `--decision off`는 질의 라우팅만 끕니다. `--mode remote`는 검색어와 제목·설명을, `--evidence jev`와 `--evidence gated`는 검색어와 첫 본문 최대 1,200자를 전송할 수 있습니다.

### 예산 500은 토큰 500개인가요?

기본값은 JSON 응답의 UTF-8 바이트 수입니다. 특정 토크나이저로 세려면 `--tokenizer`에 로컬 `tokenizer.json` 경로를 지정하세요. [컨텍스트 예산](Context-KO.md)에서 이어 읽기 예제를 볼 수 있습니다.

### 팀 작업에서 개인 메모를 제외하려면 어떻게 하나요?

`okctx agent hook --lang ko`로 프로젝트 전용 지침을 출력하세요. 비공개 자료에는 `--scope project --decision off`를 사용하고 `--mode remote`, `--evidence jev`, `--evidence gated`를 생략하세요.
