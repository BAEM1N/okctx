# 명령어와 설정

[English](CLI.md)

## 명령어 선택

| 명령 | 용도 |
|---|---|
| `paths` · `config` | 번들과 사용자 설정을 확인한다. config에 변경 옵션을 주면 저장한다. |
| `setup` | 모델, CPU 스레드와 원격 판단을 설정한다. |
| `context` | 출력량을 제한한 JSON 객체 한 개를 받는다. |
| `tree` · `search` · `grep` | 폴더 탐색, 메타데이터 검색, 본문 문구 검색을 한다. |
| `watch` | 현재 터미널에서 문서 변경을 감지한다. `--once`는 한 번 대조하고 종료한다. [자세히](Search-KO.md) |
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
