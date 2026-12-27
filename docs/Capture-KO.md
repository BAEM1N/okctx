# OKF 지식 추출과 개정

[English](Capture.md)

## 추출할 지식 하나 고르기

비밀값을 제거한 UTF-8 메모를 준비한다. H1은 하나만 쓰고 그 아래 첫 문장에 적용 상황을 적는다. 절차와 판단 근거는 독립된 제목 아래 둔다. 아래 내용을 번들 밖의 `note.md`로 저장한다.

```markdown
# 배포 전 버전 점검

릴리스 공지 전에 실행 중인 빌드가 배포 대상과 같은지 확인한다.

## 검증 방법

실행 중인 빌드 ID와 릴리스 태그를 대조한다.
```

## 초안 검토와 저장

POSIX 셸에서는 `okctx capture --kind Playbook --tag 배포 < note.md`를 쓴다. PowerShell 7에서는 `Get-Content -Raw -Encoding utf8 note.md | okctx capture --kind Playbook --tag 배포`를 쓴다. 표준 출력으로 초안을 검토한다. 새 프로젝트 파일을 만들려면 capture 인자에 `--save gate.md`를 추가한다. `okctx context "배포 전 버전 점검" --refresh --scope project --decision off`로 확인한다.

## 필드별 판단 기준

- 절차는 Playbook, 규칙은 Convention, 선택과 이유는 Decision, 조회용 사실은 Reference를 쓴다.
- 도입부가 요약에 맞지 않으면 `--description`으로 지정한다. 검색 별칭은 `--tag`로 넣는다. `--source`에는 실제 참고 원문을 넣는다. resource는 지식이 설명하는 대상 자체다.
- `generated.by`는 기본적으로 CLI 버전이다. 작성 주체가 확실할 때만 `--author team:ops`처럼 지정한다. 생성 기록의 날짜는 이번 개정일이고 최초 작성일은 별도로 보존한다. 둘 다 검증을 의미하지 않는다.
- 첫 버전은 1.0.0이다. 호환되는 단계 추가는 minor, 기존 절차를 깨는 변경은 major를 올린다.

## 개정 이력 보존

전체 새 본문을 입력하고 `--save` 대신 `--update project:gate.md --version 1.1.0`을 사용한다. 원본과 출력 초안을 비교한다. 최초 작성일과 확장 필드는 보존되며 이전 검증 표시는 제거된다. 버전을 생략하면 patch가 올라간다. 원본 파일로 바로 리다이렉트하면 입력이 잘릴 수 있다. 이전 개정본은 버전 관리에 남긴다.

## 기존 지식 가져오기와 개정

프로젝트 루트에서 `okctx init`으로 README.md, CONTRIBUTING.md, AGENTS.md, CLAUDE.md 목록을 미리 확인한다. `okctx init --from README.md --write`는 제목·설명과 입력 해시가 있는 Markdown 사본을 만든다. 여러 파일은 --from을 반복한다. 원본 전체를 복사하므로 비밀값을 먼저 확인한다. 상대 링크는 원래 경로라 조정이 필요할 수 있다. 파일별로 저장하며 재실행해도 기존 문서를 덮어쓰지 않는다. 원본 변경 시 review로 표시한다.

자료에 근거한 문서는 `--track Cargo.toml`을 추가한다. --track은 반복할 수 있다. 파일당 1 MiB 이하, 슬래시로 구분한 프로젝트 상대 경로만 허용한다. 숨김 경로나 심볼릭 링크는 제외한다. 프로젝트 루트는 번들 상위 폴더이며 docs/okf는 docs의 상위 폴더다.

1. `okctx context project:gate.md --inspect`의 첫 행에서 개정 해시를 복사한다.
2. 완성된 새 본문을 `okctx capture --update project:gate.md`의 표준 입력으로 보내 초안을 확인한다. 변경된 근거를 다시 확인한 경우에만 --track을 반복해 해시를 갱신한다.
3. 같은 본문과 옵션에 `--apply --expect DIGEST`를 추가하면 프로젝트 문서에 반영한다. 검토 이후 파일이 바뀌었으면 거부한다. 이력은 버전 관리로 남긴다. 새 문서 생성에는 하드 링크를 지원하는 파일 시스템이 필요하다.
4. 개정 시 이전 검토 표시는 해제된다. 실제로 오늘 검토한 경우에만 `--verified-by team:ops`로 검토자를 명시한다. 이 표시는 당사자의 기록이며 서명이나 사실 확인을 보증하지 않는다.
