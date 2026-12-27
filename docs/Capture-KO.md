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
