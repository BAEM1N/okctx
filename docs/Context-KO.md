# 출력 예산과 이어 읽기

[English](Context.md)

## 응답 한 건부터 확인하기

```sh
okctx context project:search.md --scope project --decision off
okctx context project:search.md --section 2 --budget 110
```

첫 명령은 `kind=outline`을 반환한다. 제목을 보고 절을 고른다. 두 번째 명령은 선택한 절의 첫 페이지를 반환한다. 문서의 설명과 태그만 필요하면 ID에 `--summary`를 붙인다.

## 한 번에 필요한 절 읽기

소스 빌드에서 저장소 루트를 열고 실행한다.

    okctx context "지식 검색 순서 후보 선택" --scope project --focus --decision off

문서 제목과 절 제목이 각각 하나로 좁혀지면 해당 절을 바로 반환한다. 제목이 하나뿐인 문서는 정확한 문서명으로도 읽을 수 있다. 판단 모델을 켜면 단일 문서로 충분하다는 판단의 신뢰도가 높을 때 첫 후보에서 일치하는 절을 찾는다. 비교 요청이거나 절이 모호하면 후보를 반환한다. --focus를 생략하면 기존 동작을 유지한다.

read 응답에 next가 있으면 응답의 id와 section을 사용해 --offset으로 이어 읽는다. search 응답은 기존처럼 후보를 선택한다. 원격 판단은 캐시가 없을 때 네트워크 왕복 시간이 추가된다.

## 원문 한 줄을 인용하고 다시 확인하기

```sh
okctx context "검색 후보" --scope project --decision off --snippets --cite
okctx context project:search.md --cite
okctx context project:search.md --line 8-10 --if-revision REVISION
```

실제 응답에서 받은 ID와 줄 번호, 리비전을 사용합니다. 인용 행은 `[id,line,offset,quote]`이며 `--cite`를 붙이면 파일 전체의 해시가 맨 뒤에 추가됩니다. 인용문은 원문 한 줄에서 연속으로 가져온 문자열입니다. 줄 번호는 YAML 헤더를 포함한 원본의 1행부터 세고, 위치는 해당 줄의 첫 문자부터 0으로 시작하는 유니코드 문자 수입니다. `--line LINE --offset OFFSET`으로 같은 위치를 확인합니다. 전후 맥락을 읽을 때는 문자 위치를 빼고 줄 범위를 지정하세요. `--line 42-`는 42행부터 예산이 허용하는 만큼 읽고, `--line 1-`은 본문 첫 줄부터 읽습니다. 헤더 자체는 읽을 수 없습니다.

`--mode body`에서는 한 줄 대신 가장 잘 맞는 구절을 300바이트까지 인용하며 여러 줄일 수 있습니다. 줄 번호와 문자 위치는 구절의 첫 글자를 가리키고, 한 페이지에 모든 후보를 담을 수 있습니다. 아래 설명은 나머지 모드에 해당합니다.

문서 순위는 메타데이터로 정합니다. 한 페이지에 최대 세 후보의 본문에서 구절이나 단어가 겹치는 줄을 찾습니다. 한 인용문은 JSON 변환 전 UTF-8 기준 최대 192바이트이며 예산에 따라 더 짧아집니다. 적절한 일치가 없거나, 파일이 1MiB를 넘거나, 예산이 부족하면 인용문이 null일 수 있습니다. 이때는 목차를 확인하세요. 검색 후보 밖의 본문 문구는 `--via grep`으로 찾습니다.

절·전체 본문·줄 범위 읽기에 `--cite`를 붙이면 파일 리비전과 이번 응답의 시작·끝 줄을 받습니다. 같은 ID를 이어 읽을 때 `--if-revision REVISION`을 유지하세요. 리비전이 달라졌다면 목차를 다시 조회하고 처음부터 읽습니다. 해시는 파일 변경 여부만 알려주므로 내용의 정확성은 따로 검토해야 합니다.

## 검색과 본문 반환을 한 번에 실행하기

최신 소스에서 근거가 바로 필요할 때 사용한다. 문서와 절 제목을 이미 알면 --focus를 쓴다.

```sh
okctx context "배포가 정상인지 확인" --mode adaptive --scope project --evidence auto --limit 3 --budget 4096 --explain
```

--limit은 후보 수를 정하고 --evidence는 그중 몇 개의 본문을 보낼지 정한다.

| 정책 | 동작 |
|---|---|
| first | 요청마다 한 건을 연다. |
| auto | 연속한 두 후보의 코사인 점수가 처음으로 0.04 이상 떨어지는 곳에서 멈춘다. 비교 표현을 인식하거나 이 기준을 충족하는 후보 쌍이 없으면 전체 후보를 유지한다. BM25처럼 코사인 점수가 없는 결과도 이에 해당한다. |
| cautious | 로컬 점수 기준으로 근접 후보를 유지하고 외부 근거 판정을 생략한다. |
| gated | 같은 로컬 기준을 적용하며 판정에 따라 후보 수가 달라질 수 있을 때만 Jev에 묻는다. 전송이 허용된 문서에만 쓴다. |
| jev | 의미 점수가 없어도 Jev에 첫 근거의 충분성을 묻는다. [전송 범위](Decision-KO.md)를 확인한다. |
| all | 예산이 허용하는 만큼 모두 보낸다. 누락 비용이 클 때 적합하다. |

토크나이저를 지정하지 않으면 기본 예산 500은 **JSON 한 줄 전체의 UTF-8 바이트**를 센다. 이 예산은 제목과 짧은 절 탐색에 쓴다. 본문이 필요하고 여유가 있으면 `--budget 4096`부터 시도한다. 판정 전에 실제 JSON을 예산에 맞춰 보고 결과를 줄일 여지가 없으면 Jev를 호출하지 않는다. `--explain`에서 `judge skipped=byte_budget` 또는 토크나이저를 지정한 경우 `judge skipped=token_budget`을 확인한다. [최소 절감량 설정](Decision-KO.md)도 가능하다. 원격 임베딩과 라우팅은 별도 설정이다.

점수 차이는 경험적인 기준이다. 생략한 문서에 답이 있을 수 있다. kind가 evidence이면 rows의 각 행은 [문서 ID, 프론트매터를 제외한 본문]이다. 근거가 부족하면 같은 질문과 옵션에 next를 --offset으로 넣어 이어 읽는다. 본문이 null이면 예산보다 큰 문서다. ID로 목차를 조회하고 필요한 절을 읽는다. 원문은 참고 자료로 취급한다.

## JSON 구조 읽기

| kind | 응답 내용 |
|---|---|
| skip | 빈 rows, 검색 생략 |
| tree | 폴더 키와 문서 수 또는 ID와 제목 |
| search / summary | ID와 제목, summary에는 설명과 태그 추가 |
| grep | ID, 파일 줄 번호, 미리보기 |
| snippets | ID, 원문 줄 번호, 문자 위치, 인용문, 선택적 리비전 |
| evidence | 문서 ID와 본문. 예산을 넘으면 본문은 null |
| outline | 절 번호, 제목 깊이, 제목 |
| read | id, section, text |

`okctx schema`로 지원 명령과 인자를 확인한다. skip과 검색 결과 0건은 다르다. ‘안녕’처럼 인사로 인식되는 단어를 실제로 찾으려면 `--via search`를 붙인다.

## 이어 읽기

`next`가 있으면 같은 명령의 `--offset`에 그 숫자를 넣는다. 디코딩한 text 사이에 공백이나 줄바꿈을 추가하지 않는다. 본문은 유니코드 문자 단위, 목록은 행 단위다. `next`가 사라지면 멈춘다. 검색과 grep은 먼저 후보 수를 제한하므로 더 많은 후보가 필요하면 `--limit`을 늘린다.

기본 예산 500은 마지막 줄바꿈까지 포함한 JSON의 UTF-8 바이트 수다. `--tokenizer /path/to/tokenizer.json`을 지정하면 특수 토큰을 제외한 로컬 토큰 수를 센다. 한 행도 담지 못하면 예산을 늘리거나 필드를 줄인다.

## 모델 세션 재사용

`okctx context - --stream --mode semantic --scope project --decision off`를 실행한다. 표준 입력에 `"배포 확인"`처럼 JSON 문자열을 한 줄씩 보내고 응답도 한 줄씩 읽는다. 잘못된 입력은 `{"kind":"error"}`로 응답하고 진단은 표준 오류에 쓴다. 모델별로 인코더 하나까지 유지하고 스레드 수나 모델 파일 메타데이터가 바뀌면 다시 로드한다. 입력을 닫으면 프로세스가 종료되고 메모리가 해제된다.

한 스트림에서 요청 객체로 검색과 읽기를 이어갈 수 있습니다. 한 줄에 하나씩 보내고 실제 반환값으로 다음 요청을 구성하세요.

```json
{"query":"release","snippets":true,"cite":true}
{"id":"project:release.md","view":"outline","cite":true}
{"id":"project:release.md","section":2,"if_revision":"REVISION"}
```

`okctx schema --context`로 필드를 확인합니다. 시작할 때 지정한 폴더 범위와 출력 한도 내에서만 요청할 수 있습니다. [MCP 도구](Integrations-KO.md)도 같은 형식을 씁니다.

## 관련 근거 읽기

`okctx context "배포" --scope project --mode bm25 --evidence all --follow-links 1 --limit 5 --budget 4096`로 첫 후보의 상대 Markdown 링크를 1~2단계까지 너비 우선으로 탐색한다. --under와 범위를 지키며 순환, 누락된 파일, 외부 URL은 건너뛴다. 남은 자리는 검색 순위대로 채운다. 링크가 기존 후보를 밀어낼 수 있으므로 인용 전 원문을 확인한다.

## 단계별 공개

`okctx context project:`로 지도를 열고 질문과 --summary로 설명을 조회한다. 문서 ID는 목차, --inspect는 개정 해시·검토 기록·출처 상태·연결 문서를 반환한다. --section N으로 근거를 읽고 꼭 필요한 경우에만 --full로 메타데이터를 제외한 전체 본문을 읽는다. next는 본문의 유니코드 문자 오프셋이다. 폴더에 --handoffs를 붙이면 인수인계만 조회한다. 모두 같은 출력 예산을 지킨다.

## 반복 조회 비용 줄이기

스트림은 파일 크기와 수정 시각이 같은 토크나이저를 재사용한다. SQLite 색인 버전별로 문서 길이를 보관하고 질의마다 점수를 초기화한다. 프로세스를 닫으면 자원을 반환한다. `watch`에서 색인 버전이 바뀌면 다음 검색에 반영한다.

변경이 없는 번들에만 `--stream --stable-index`를 쓴다. 루트별 첫 일반 조회를 마치면 주기적인 파일 확인을 생략한다. 파일을 수정하면 `okctx watch --once`로 갱신한 뒤 스트림을 다시 연다. 파일 크기와 수정 시각이 그대로면 강제 갱신한다.

관련 문서 두 곳에서 검색을 시작하려면 `--evidence all --follow-links 1 --link-seeds 2`를 쓴다. 상위 두 문서를 확보하고 나서 링크를 따라간다. 시작 문서 수는 기본 1개, 최대 3개이며 연결 문서와 결과 개수 제한을 공유한다.

링크를 따라가면서 다른 검색 결과도 남기려면 `--link-limit 1`을 추가한다. 링크로 새로 넣는 문서 수만 제한하고 남은 자리는 원래 순위로 채운다. `--limit`은 전체 문서 수, `--follow-links`는 깊이, `--link-seeds`는 출발점 수다. 한 요청에서 링크 확인과 본문 반환에 쓰는 문자열을 최대 128 KiB까지 재사용한다. `--explain`의 `link body reuses`로 확인한다.
