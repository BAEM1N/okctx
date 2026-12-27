# 링크 검사와 문제 해결

[English](Audit.md)

## 먼저 한 문서의 결과만 보기

```sh
okctx audit --id project:search.md --days 180
okctx audit --days 180
```

ID 필터는 출력만 줄인다. 역링크 계산에는 프로젝트 번들 전체를 읽는다. 기본 범위는 프로젝트다. 상대 Markdown 링크와 출처 참조를 바탕으로 링크, 역링크, 누락 대상을 찾는다. 외부 URL에는 접속하지 않는다. 번들 예약 파일 index.md와 log.md는 개념 그래프에서 제외된다.

## 결과에 따라 조치하기

오래된 문서는 원자료와 대조한다. 마지막 변경일을 쓰고 없으면 작성일로 계산한다. 미래 날짜와 날짜가 없는 문서는 출처를 확인한다. 제목이 같거나 공백을 정규화한 본문이 같으면 중복 후보다. 합치기 전에 적용 범위와 역링크를 확인한다. audit은 문서를 수정하지 않는다.

## 검색 결과가 없을 때

1. `okctx paths`와 `okctx config`로 위치와 설정을 확인한다. 호출할 때마다 같은 프로젝트 경로를 유지한다.
2. UTF-8 Markdown 첫 줄부터 하이픈 세 개로 구분한 YAML이 있고 type이 비어 있지 않은 문자열인지 확인한다. 숨김 항목은 건너뛴다.
3. `okctx tree project: --refresh`로 색인을 갱신한다. 캐시된 색인은 최대 60초 동안 재사용될 수 있다.
4. `okctx grep "키워드" --scope project --explain`으로 본문도 찾는다. 메타데이터에 없어도 본문에는 있을 수 있다.
5. 런타임 문제라면 `--mode bm25`로 검색하고 실행 파일 옆 런타임을 확인한 뒤 임베딩을 다시 켠다.

## 입력 변경

inputs는 추적한 프로젝트 파일과 저장된 해시를 대조해 unchanged, changed, unavailable로 표시한다. needs_review는 날짜, 누락된 링크, 검토 대상 문서를 직접 참조하는 경우도 포함한다. review_links에서 관련 문서를 확인한다. verification_recorded는 검토자와 날짜가 기록됐다는 뜻이다. `okctx session finish`는 출력 예산 안에서 검토 대상을 보여 주며 문서를 수정하지 않는다.
