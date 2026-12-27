# 출력 예산과 이어 읽기

[English](Context.md)

## 응답 한 건부터 확인하기

```sh
okctx context project:search.md --scope project --decision off
okctx context project:search.md --section 2 --budget 110
```

첫 명령은 `kind=outline`을 반환한다. 제목을 보고 절을 고른다. 두 번째 명령은 선택한 절의 첫 페이지를 반환한다. 문서의 설명과 태그만 필요하면 ID에 `--summary`를 붙인다.

## JSON 구조 읽기

| kind | 응답 내용 |
|---|---|
| skip | 빈 rows, 검색 생략 |
| tree | 폴더 키와 문서 수 또는 ID와 제목 |
| search / summary | ID와 제목, summary에는 설명과 태그 추가 |
| grep | ID, 파일 줄 번호, 미리보기 |
| outline | 절 번호, 제목 깊이, 제목 |
| read | id, section, text |

`okctx schema`로 지원 명령과 인자를 확인한다. skip과 검색 결과 0건은 다르다. ‘안녕’처럼 인사로 인식되는 단어를 실제로 찾으려면 `--via search`를 붙인다.

## 이어 읽기

`next`가 있으면 같은 명령의 `--offset`에 그 숫자를 넣는다. 디코딩한 text 사이에 공백이나 줄바꿈을 추가하지 않는다. 본문은 유니코드 문자 단위, 목록은 행 단위다. `next`가 사라지면 멈춘다. 검색과 grep은 먼저 후보 수를 제한하므로 더 많은 후보가 필요하면 `--limit`을 늘린다.

기본 예산 500은 마지막 줄바꿈까지 포함한 JSON의 UTF-8 바이트 수다. `--tokenizer /path/to/tokenizer.json`을 지정하면 특수 토큰을 제외한 로컬 토큰 수를 센다. 한 행도 담지 못하면 예산을 늘리거나 필드를 줄인다.
