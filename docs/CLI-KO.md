# 명령어와 설정

[English](CLI.md)

## 명령어 선택

| 명령 | 용도 |
|---|---|
| `paths` · `config` | 번들과 사용자 설정을 확인한다. config에 변경 옵션을 주면 저장한다. |
| `setup` | 모델, CPU 스레드와 원격 판단을 설정한다. |
| `doctor` | 자료와 설정을 오프라인으로 점검한다. `--check`를 붙이면 경고 또는 오류가 있을 때 실패 코드로 종료한다. |
| `connect` | [지침 두 줄](Agents-KO.md)을 미리 보고 적용·점검·제거한다. |
| `mcp` · `hint` | 로컬 도구 한 개를 제공하거나 질문에 맞는 참조를 제안한다. [클라이언트 설정](Integrations-KO.md) |
| `init` | 프로젝트 기본 문서 목록을 확인하고 `--write`로 없는 개념만 가져온다. |
| `handoff` · `session` | 인수인계 초안을 작성하거나 작업을 재개·점검한다. |
| `context` | 출력량을 제한한 JSON 객체 한 개를 받는다. |
| `find` | 파일명이나 경로의 일부로 문서 ID를 찾는다. [자세히](Search-KO.md) |
| `tree` · `search` · `grep` | 폴더 탐색, 메타데이터 검색, 본문 문구 검색을 한다. |
| `watch` | 현재 터미널에서 문서 변경을 감지한다. `--once`는 한 번 대조하고 종료한다. `--warm`은 검색용 색인을 미리 만들고 `--status`는 색인 상태를 보여 준다. [자세히](Search-KO.md) |
| `outline` · `read` | 절 번호를 확인하거나 Markdown 원문을 읽는다. |
| `template` · `capture` | 빈 양식을 만들거나 메모를 변환한다. |
| `audit` | 참조 및 중복 후보를 살핀다. |
| `agent` · `hook` · `guide` | 내장 팀 지침, 개인용 지침 또는 필드 정의를 출력한다. |
| `decide` | 제공자에게 검색 방식을 묻는다. 기본적으로 Jev를 호출할 수 있다. |
| `schema` | 명령 및 응답 구조를 JSON으로 출력한다. |

```sh
okctx --help
okctx context --help
okctx agent --help
```

## 경로 우선순위

`--project`와 `--global`이 각 환경 변수보다 우선한다. 설정하지 않으면 프로젝트를 탐색하고 개인 번들을 찾는다. 개인 번들은 실행 파일 옆 `okctx.global`도 확인한다. 캐시에 메타데이터가 남을 수 있으므로 사용자 전용 경로를 쓴다.

| 환경 변수 | 기본값 |
|---|---|
| `OKCTX_PROJECT` | `okf/`, `.okf/`, `docs/okf/` |
| `OKCTX_GLOBAL` | `$HOME/.okf` |
| `OKCTX_CONFIG` | `$HOME/.okctx/settings.json` |
| `OKCTX_CACHE` | `$HOME/.okctx/cache` |
| `OKCTX_MODELS` | `$HOME/.okctx/models` |

환경 변수를 지정하지 않으면 새 설정이 생기기 전까지 기존 ~/.config/okctx/settings.json을 읽는다. 새 모델 디렉터리가 없고 기존 ~/.cache/okctx에 모델이 있으면 이를 계속 사용한다. okctx paths로 실제 사용 경로를 확인한다.

cache/search.sqlite3에 번들별 메타데이터, 문서별 단어 빈도, 모델별 임베딩과 HNSW 그래프를 저장한다. 일반 검색은 파일 크기와 수정 시각을 비교해 추가·수정·삭제를 반영한다. 두 값이 같은 수정은 --refresh로 강제 갱신한다. context와 search --cached는 최대 60초 동안 파일 확인을 생략할 수 있다.

반복 작업은 [스트림과 토큰 예산](Context-KO.md)을 참고한다. 선택 기능인 원격 임베딩은 `OKCTX_EMBEDDING_URL`, `OKCTX_EMBEDDING_KEY`, `OKCTX_EMBEDDING_MODEL`을 쓴다. Jev는 별도의 `LITELLM_BASE_URL`, `LITELLM_API_KEY`를 사용한다. 키는 번들 외부에 보관하고 [전송 범위](Decision-KO.md)를 확인한다.

## 소스 빌드에서 확인할 옵션

- `agent hook --markdown DIR`과 `context --markdown DIR`로 [기존 문서](Markdown-KO.md)를 탐색한다. 여러 프로젝트에 설정할 때는 `--if-present`로 참조 문서가 없는 곳을 건너뛴다.
- `--follow-links 1 --link-seeds 2 --link-limit 1`로 [링크 탐색](Context-KO.md) 범위를 정한다.
- `--judge-min-savings N`은 [Jev 근거 판정](Decision-KO.md)에 쓰는 최소 절감 가능량이다.
- 기존 Markdown에서 검색 결과가 없을 때 [한 단계 탐색](Markdown-KO.md)을 원하면 `--tree-on-miss`를 지정한다.
- `agent hook --markdown docs --map-bytes 500`은 두 번째 줄에 [경로 ID 예시](Markdown-KO.md)를 덧붙입니다.
- `--semantic-on-miss N`은 Markdown 검색이 비었을 때 문서 수가 N 이하면 로컬 임베딩으로 다시 검색합니다.
- `--remote-candidates 15`는 [원격 임베딩](Search-KO.md)에 보내는 문서를 최대 15개로 제한한다. `--mode remote`를 함께 지정한다.
- `--no-model-timeout`을 쓰면 모델 응답을 기다린다. [게이트웨이 동작](Decision-KO.md)을 확인한다.
- `--decision-cache-only`는 저장된 라우팅과 근거 판정만 사용합니다. [원격 임베딩은 별도입니다](Decision-KO.md).
- `--overlap-routing`으로 스트림의 실시간 라우팅과 질문 인코딩을 함께 실행할 수 있습니다. [추가 CPU 사용 조건](Decision-KO.md)

- 설치한 바이너리의 `okctx schema`나 `--help`에서 지원 여부를 확인한다.
