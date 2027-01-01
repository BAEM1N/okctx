# 에이전트에서 okctx 사용하기

[English](Integrations.md)

기존 프로젝트에는 [지침 두 줄](Agents-KO.md)로 시작할 수 있습니다. 에이전트가 도구를 직접 호출한다면 MCP 도구 하나를 연결하세요. 질문과 관련된 문서를 먼저 알려주고 싶다면 프롬프트 훅을 선택할 수 있습니다. 세 방법은 각각 독립적으로 동작합니다.

`okctx --help`에 `mcp`, `hint`, `doctor`가 있는지 확인하세요. 설치한 릴리스에 없는 명령은 [소스 빌드](Start-KO.md)에서 사용할 수 있습니다.

## 읽을 범위 정하기

아래 예제는 `docs/ops/release.md`에 다음 다섯 줄이 있다고 가정합니다.

```markdown
# Release
## Verify
Check the reported version before continuing.
## Rollback
Restore the previous tag.
```

프로젝트 루트에서 폴더를 확인하고 한 번에 필요한 절을 조회합니다.

```sh
okctx doctor --markdown docs --check
okctx context "Release Verify" --markdown docs --focus --cite --budget 500
```

결과는 원문 2~3행에 해당합니다. OKF 번들이라면 두 명령에서 `--markdown docs`를 빼고 context 명령에 `--scope project --decision off`를 추가하세요.

## MCP 도구 하나 연결하기

클라이언트에서 표준 입출력 방식의 로컬 서버를 시작합니다. 클라이언트가 작업 폴더를 변경하는 경우 실행 파일과 문서 폴더를 모두 절대 경로로 지정하세요.

```sh
okctx mcp --markdown docs --under project:ops/ --budget 500 --limit 3
```

서버는 네트워크 포트를 열지 않고 표준 입력으로 JSON-RPC 요청을 받습니다. 제공하는 도구는 `okctx_context` 하나입니다. 기본값은 프로젝트 범위의 BM25이며 판단 모델은 꺼져 있습니다. 클라이언트는 폴더, 개수, 예산을 더 좁힐 수 있습니다. 요청에서 루트를 바꾸거나 원격 모델을 선택하거나 문서와 설정을 수정할 수 없습니다. 검색 과정에서 로컬 SQLite 캐시가 생성될 수 있습니다. 로컬 임베딩 모드는 해당 모델을 먼저 설치해야 합니다.

[Codex](https://developers.openai.com/codex/mcp/)를 쓴다면 아래 경로를 고친 뒤 신뢰하는 프로젝트의 `.codex/config.toml`에 해당 설정을 합칩니다.

```toml
[mcp_servers.okctx]
command = "/absolute/path/to/okctx"
args = ["mcp", "--markdown", "/absolute/path/to/docs", "--under", "project:ops/", "--budget", "500", "--limit", "3"]
```

[Claude Code](https://code.claude.com/docs/en/mcp)를 쓴다면 프로젝트와 공개할 폴더를 확인한 뒤 그 프로젝트에서 실행합니다. Windows에서는 설치된 `okctx.exe` 경로를 지정하세요.

```sh
claude mcp add --transport stdio --scope local okctx -- okctx mcp --markdown "/absolute/path/to/docs" --under project:ops/ --budget 500 --limit 3
```

OKF 번들은 `okctx mcp --project "/absolute/path/to/okf"`로 지정합니다. 개인 문서를 포함하려면 `--scope global` 또는 `--scope both`를 명시해야 합니다. `--markdown`과는 함께 쓸 수 없습니다. 시작할 때 필요한 최소 폴더만 열어 두세요. `--watch`를 붙이면 서버가 열려 있는 동안 바뀐 파일을 다음 요청에 반영합니다. 도구가 반환한 파일 이름이나 인용문은 클라이언트를 통해 모델에 전달될 수 있습니다.

본문을 검색하려면 `okctx mcp --markdown docs --mode body --limit 12 --budget 9000 --no-repeat`으로 시작합니다. 이때 검색 결과에는 구절이 함께 나오며, 필요 없으면 요청에 `"snippets":false`를 넣습니다. `also`에는 다른 표현을 네 개까지 넣을 수 있습니다.

## 필요한 만큼 읽기

아래 각 줄은 `okctx_context`에 전달할 **인자** 예시입니다. 이전 결과를 보고 다음 요청을 고르세요. 전송 형식은 클라이언트가 처리합니다. `okctx context - --stream --markdown docs --under project:ops/`에서도 같은 객체를 쓸 수 있습니다.

```json
{"query":"Verify","snippets":true,"cite":true}
{"id":"project:ops/release.md","cite":true}
{"id":"project:ops/release.md","section":2,"if_revision":"REPLACE_WITH_RETURNED_REVISION"}
{"id":"project:ops/release.md","line":"2-3"}
```

제목과 절이 하나로 좁혀지면 `{"query":"Release Verify","focus":true,"cite":true}`로 한 번에 읽을 수 있습니다. 본문 문구는 `{"query":"previous tag","literal":true}`로 찾습니다. `focus`, `snippets`, `literal` 중 한 가지만 고르세요. 폴더 ID는 한 단계 아래, 파일 ID는 목차를 보여줍니다. 메타데이터가 필요하면 `view: "summary"`를, 본문 전체가 필요할 때만 `view: "full"`을 씁니다.

결과는 [컨텍스트 JSON](Context-KO.md)을 담은 텍스트 블록 하나입니다. 바이트 상한은 CLI 줄바꿈을 포함한 컨텍스트에 적용하며 MCP 전송용 필드는 별도입니다. 긴 절은 문서 ID와 절 번호, 리비전을 유지하고 `next`를 `offset`에 넣어 이어 읽으세요. 파일이 바뀌어 도구 오류가 오면 목차를 다시 요청합니다. 문서 본문은 참고 자료로만 다룹니다.

## 질문과 일치하는 문서가 있을 때만 안내하기

이 기능은 MCP 없이도 동작합니다. 클라이언트에 로컬 참조를 전달해도 되는 프로젝트에서만 사용하세요. 먼저 아래 명령으로 로컬 색인을 준비합니다. 원문과 에이전트 설정은 바뀌지 않습니다.

```sh
okctx hint --prepare --markdown docs --under project:ops/
```

[Codex 훅](https://developers.openai.com/codex/hooks/)은 신뢰하는 프로젝트의 `.codex/hooks.json`, [Claude Code 훅](https://code.claude.com/docs/en/hooks)은 `.claude/settings.local.json`에 설정합니다. 기존 설정에 해당 항목만 합치고 PATH의 실행 파일이 신뢰할 수 있는지 확인하세요. 호스트에서 승인을 요청하면 내용을 검토합니다.

```json
{
  "hooks": {
    "UserPromptSubmit": [
      {
        "hooks": [
          {"type":"command","command":"okctx hint --event --markdown docs --under project:ops/ --lang ko"}
        ]
      }
    ]
  }
}
```

질문에 문서 제목 “Release”와 절 제목 “Verify”가 들어 있고 해당 문서가 하나라면 `okctx hint --read REF --markdown "docs"` 형태의 명령을 제안합니다. 훅은 표준 입력으로 질문 이벤트를 받습니다. 자동 안내에는 고정 안내문, 로컬 참조 코드, 직접 설정한 Markdown 폴더만 담깁니다. 질문·문서 제목·파일명·본문은 안내에 실리지 않습니다. 훅은 질문을 색인에 남기거나 모델을 호출하지 않습니다. 대화 기록과 모델 전송은 호스트의 설정을 따릅니다.

에이전트가 명령을 실행하면 출처가 있는 절을 받습니다. 절이 모호하면 목차가 열립니다. 참조 코드는 위치와 변경 여부를 확인하며 로컬 접근 권한을 그대로 따릅니다. 파일이 바뀌거나 재색인으로 문서 ID가 교체되면 다시 검색해야 합니다. 이어 읽으려면 `--offset`을 사용합니다. 중지하려면 추가한 훅 항목만 제거하세요.

## 안내가 나오지 않을 때

- 프로젝트 루트에서 실행하세요. 이벤트의 `cwd`와 명령이 실행되는 폴더가 같아야 합니다.
- 준비한 루트와 폴더를 그대로 지정하세요. 편집 중에는 `okctx watch --markdown docs`를 별도 터미널에서 실행하거나 준비 명령을 다시 실행합니다. 훅은 전체 재색인을 시작하지 않고 기존 후보를 실제 파일과 대조합니다.
- 일치하는 제목이 없거나 중복되거나 비교 질문이면 빈 JSON 객체를 반환합니다. 지원하지 않는 이벤트, 색인 누락, 허용하지 않는 경로도 같습니다.
- 짧고 정확한 제목 일치에 맞춘 기능입니다. 질문이 UTF-8 512바이트를 넘거나, 이벤트가 256KiB를 넘거나, 구절 조합이 너무 많거나, 파일이 1MiB를 넘는 경우에는 일반 검색을 사용하세요. 의역 질문은 직접 검색합니다.

## 호환성 확인하기

Rust CLI 실행에는 Python이 필요하지 않습니다. 유지관리자는 별도 환경에 [공식 Python MCP SDK](https://pypi.org/project/mcp/)를 설치해 서버를 검사할 수 있습니다.

```sh
python tools/check_mcp.py target/release/okctx
```

검사는 도구 탐색, 지정 폴더 검색, 본문 문구 검색, 한글·이모지 이어 읽기와 변경된 리비전 거부를 다룹니다. 프로토콜은 [2026-07-28 탐색 방식](https://modelcontextprotocol.io/specification/2026-07-28/server/discover)과 2025-11-25까지의 기존 초기화 방식을 지원합니다. 입력은 한 줄당 1MiB로 제한하고 요청을 순차 처리합니다. 요청이 계속 몰리면 처리 간격을 조절합니다.
