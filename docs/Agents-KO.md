# Codex와 Claude Code 에이전트 지침

[English](Agents.md)

## 팀 프로젝트에 연결하기

프로젝트 폴더에서 다음 명령으로 두 줄을 출력한다. Codex는 `AGENTS.md`, Claude Code는 `CLAUDE.md`의 기존 내용 끝에 출력된 두 줄을 한 번만 붙인다. 조직의 기존 지침은 유지한다.

```sh
okctx agent hook --lang ko
```

실행 파일에 지침이 들어 있다. 프로젝트 문서나 네트워크가 없어도 에이전트는 필요할 때 아래 명령으로 세부 규칙을 가져올 수 있다.

| 필요한 순간 | 명령 |
|---|---|
| 검색 범위와 출력량 결정 | `okctx agent context --lang ko` |
| 근거 검토와 인용 | `okctx agent evidence --lang ko` |
| 지식 저장 전 검토 | `okctx agent capture --lang ko` |

## 개인 환경에서 사용하기

`okctx hook`은 프로젝트와 개인 번들을 함께 검색하고 설정된 제공자를 사용하는 짧은 지침을 출력한다. 개인 자료를 포함해도 되는 작업에서만 사용한다. `--scope project`는 문서 범위를 제한하고 `--decision off`는 검색어의 게이트웨이 전송을 막는다. 두 옵션의 역할이 다르다.

## 배포 확인 질문에 답하기

“배포를 계속하기 전에 무엇을 대조해야 하나?”라는 질문을 받았다고 가정한다. 압축을 푼 폴더의 영문 예제로 확인한다.

```sh
okctx context deploy --scope project --decision off --budget 500
okctx context project:release.md --scope project --decision off
okctx context project:release.md --scope project --decision off --section 2
```

답변 예시는 “실행 중인 빌드 ID와 릴리스 태그를 대조하고, 다르면 배포를 일시 중지합니다(근거 project:release.md, 2절 Check the version).”이다. 실제 배포 상태를 확인했다고 말하지 않는다. 근거가 충분하면 다른 절을 읽지 않는다.

## 작업을 마칠 때

일회성 로그, 개인정보, 검증 전 가설은 제외한다. 같은 절차가 있는지 먼저 검색하고 [지식 추출](Capture-KO.md)에 따라 초안을 만든다. 문서가 충돌할 때는 [근거 판단](Evidence-KO.md)을 따른다.
