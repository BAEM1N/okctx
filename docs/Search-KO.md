# 로컬 검색과 CPU 임베딩 조정

[English](Search.md)

## 검색 대상 고르기

BM25는 제목·태그·경로·유형·설명을 평가한다. 한글은 어절과 겹치는 두 음절 조각을 함께 사용한다. 본문에 있는 정확한 문구는 grep으로 찾는다. 문서마다 첫 일치 줄을 반환하며 ripgrep을 사용할 수 있다.

```sh
okctx search deploy --scope project --mode bm25 --compact
okctx grep "build ID" --scope project --explain
```

## 문서 전체로 순위 매기기

`--mode body`는 제목·태그·경로·유형·설명뿐 아니라 본문 전체로 순위를 매긴다. 답이 긴 문서의 어느 곳에나 있을 수 있거나, 설명이 없거나 부실한 문서 모음에 쓴다.

```sh
okctx context "테넌트 키 교체 주기" --scope project --mode body --limit 5
okctx context "테넌트 키 교체 주기" --scope project --mode body --evidence all --limit 3 --budget 20000
```

처음 쓸 때 모든 문서를 한 번 읽어 캐시 폴더의 `body-v1`에 [Tantivy](https://github.com/quickwit-oss/tantivy) 색인을 만든다. 다음부터는 바뀐 파일만 반영한다. 색인에는 단어와 문서 번호만 저장하고 본문은 넣지 않는다. 모델이나 네트워크도 쓰지 않는다. 제목은 세 번 나온 것으로 계산한다. 그다음 상위 100개 문서를 다시 읽어, 질문에서 가까이 있는 단어가 본문에서도 네 단어 안에 함께 나오는 문서를 위로 올린다. 영어는 어미가 달라도 찾고, 한글은 BM25와 같이 겹치는 두 음절 조각을 사용한다.

`--snippets`를 붙이면 문서마다 가장 잘 맞는 구절을 300바이트까지 줄 번호와 함께 보여 준다. 문서를 통째로 열지 않고 그 줄부터 이어 읽을 수 있다.

```sh
okctx context "진동이 높으면 누구에게 연락하나" --scope project --mode body --snippets --limit 10 --budget 8000
okctx context project:ops/pumps.md --line 42- --budget 3000
```

어떤 표현으로 적혀 있을지 모르면 `--also`로 다른 표현을 네 개까지 더한다. 표현마다 순위를 매긴 뒤 역순위 결합(RRF)으로 합치므로 같은 문서는 한 번만 나온다.

```sh
okctx context "진동이 높으면 누구에게 연락하나" --also "펌프 진동 비상 연락처" --scope project --mode body --snippets --limit 12 --budget 9000
```

에이전트가 여러 번 검색하면 같은 구절이 자주 되풀이된다. 스트림이나 MCP 서버에 `--no-repeat`을 붙이면 이미 보낸 구절은 `[id,line]`로 짧게 보낸다. 앞선 결과가 대화에 남아 있을 때만 쓴다.

기본값으로 쓰려면 `okctx config --mode body`를 실행한다. `--under`, `--snippets`, `--evidence`, `--markdown`, 스트림, `okctx mcp --mode body`와 함께 쓸 수 있다. `--focus`, `--rrf`, `--rerank`, `--exact`와는 함께 쓸 수 없다. 공간을 비우려면 `body-v1` 폴더를 지운다.

## 본문 검색 엔진

기본 `auto`는 내장 Rust 검색을 사용하고 요청한 결과 수를 채우면 멈춘다. `--engine rust`와 `--engine rg`로 비교한다. rg가 없으면 Rust를 사용한다. 후보의 마크다운 본문에서 일치 줄을 확인한다.

소수의 결과를 요청하면 최대 32개 경로를 순서대로 먼저 확인하고, 부족하면 파일을 묶어 병렬로 읽는다. 기본 상한은 Linux와 macOS에서 4개, Windows에서 8개다. 먼저 끝난 파일과 관계없이 경로 순으로 결과를 반환한다. 필터를 만드는 경우를 제외하고 각 파일은 본문에서 처음 일치한 줄까지 읽는다. 이미 시작한 묶음은 요청한 개수보다 더 많은 파일을 읽을 수 있다. `okctx grep "배포 확인" --threads 1 --explain`으로 직렬 실행할 수 있다. 스레드 상한은 1~16이며 해당 명령의 내장 검색에만 적용한다. 임베딩과 외부 rg 설정은 그대로 유지한다.

반복 검색은 `okctx grep "배포 확인" --engine indexed --explain`으로 시험한다. 첫 검색은 해당 범위를 읽고 문서당 512바이트의 필터를 SQLite에 저장한다. UTF-8 3바이트 미만은 필터를 건너뛴다. 외부 편집은 최대 60초 늦게 반영될 수 있으므로 즉시 확인하려면 `--refresh`를 붙인다. `okctx setup --grep-index on`으로 기본 사용을 켠다. 끄더라도 기존 필터는 남는다.

## Trigram 역색인과 파일 변경 감지

`indexed`는 소문자로 바꾼 본문을 UTF-8 3바이트씩 겹쳐서 해시한다. 필터가 128개 이상 모이면 최대 512개 문서 단위로 묶어 검색어에 해당하는 비트맵만 읽는다. 작은 묶음과 최근 변경분은 문서별 필터를 쓴다. 기존 필터는 첫 사용 시 변환한다. 해시 충돌이 있을 수 있어 최종 일치 여부와 줄 번호는 원문으로 확인한다. `--explain`의 `trigram_segments`는 조회한 묶음 수, `posting_bytes`는 요청한 비트맵 바이트 수다. 실제 디스크 읽기량과 다를 수 있다.

```sh
okctx watch --once
okctx watch --scope project --debounce-ms 150
```

첫 명령은 파일 크기와 수정 시각을 한 번 대조하고 종료한다. 두 번째는 현재 터미널에서 파일 이벤트를 모아 변경된 경로의 메타데이터와 BM25를 갱신한다. 다른 터미널에서 같은 캐시를 사용해 검색한다. 삭제된 문서는 즉시 후보에서 빠지고 새 본문 필터는 다음 색인 검색에서 만든다. 폴더 이동이나 이벤트 누락 신호가 있으면 목록을 다시 대조한다. 수정 시각과 크기가 모두 보존된 변경을 놓친 경우 `grep --refresh`로 다시 읽는다.

감시 기본 범위는 프로젝트다. `--scope global` 또는 `--scope both`로 변경한다. 시작 시 존재하는 번들만 감시한다. JSON 한 줄에 `ready`, `delta`, `reconciled` 또는 `checked`와 리비전을 반환한다. Ctrl+C로 종료한다. 설치 시 서비스를 등록하지 않는다.

## 파일명으로 바로 찾기

파일명이나 경로의 일부를 알면 `find`를 쓴다. 본문을 열지 않고 문서 ID만 반환한다.

```sh
okctx find release --scope project
okctx find ops/ --prefix --scope project --count
okctx find 배포 --markdown docs --limit 10
```

대소문자를 구분하며 `*`나 `%`도 글자 그대로 찾는다. `--prefix`는 상대 경로의 앞부분만 비교한다. `--count`는 ID 대신 전체 개수를 반환한다. 다음 페이지는 응답의 `next`를 `--offset`에 넣어 읽는다. `find`는 `context --via path`와 같은 결과를 낸다.

문서가 1,024개 이상이면 경로 색인을 한 번 준비해 둔다. 이후 검색과 감시가 바뀐 구간만 갱신한다.

```sh
okctx watch --once --warm
okctx watch --status
```

`--status`는 마지막으로 색인한 문서 수와 준비된 색인 크기를 보여 준다. 원본 폴더를 다시 확인하지 않으므로 파일이 최신이라는 뜻은 아니다. `path_pages`가 0이면 경로 색인이 없는 상태이고, 이때 `find`는 SQLite 경로 목록을 훑는다.

여러 번 찾을 때는 세션을 열어 둔다. 표준 입력에 JSON 문자열을 한 줄씩 보내면 응답도 한 줄씩 나온다.

```sh
okctx find - --stream --watch --scope project
```

`--watch`는 세션이 열려 있는 동안 파일 변경을 다음 요청에 반영하고, 입력이 끝나면 감시도 끝낸다. 별도 서비스는 등록하지 않는다. `context - --stream`과 `mcp`에도 붙일 수 있다.

합성 문서 5만 건(Linux, 준비된 색인)에서 파일명 일부로 찾은 시간의 중앙값이다. 이전 방식은 경로 색인을 넣기 전 빌드다.

| 실행 방식 | 이전 | 현재 |
|---|---:|---:|
| 명령을 매번 실행 | 24.52ms | 9.88ms |
| 열어 둔 세션의 첫 요청 | 23.61ms | 7.34ms |
| 열어 둔 세션의 33번째 이후 요청 | 8.12ms | 0.11ms |

요청 14,040건의 응답이 두 빌드에서 바이트까지 같았다. 처음 준비하는 데 약 5.4초가 걸렸고 색인 파일은 1.1MiB 늘었다. 문서가 32개뿐인 폴더처럼 원래 빠르던 검색은 거의 달라지지 않는다. 재현 스크립트는 `bench/paired_path_streams.py`다.

## 폴더 안에서만 검색하기

```sh
okctx context --markdown docs --under project:ops/ "Release Verify" --focus --cite
okctx watch --markdown docs --once
okctx watch --markdown docs --debounce-ms 150
```

`--under`는 선택한 폴더의 문서 수, 평균 문서 길이와 단어 빈도로 BM25 점수를 계산합니다. 다른 폴더의 문서는 점수에 반영하지 않습니다. 기존 색인이 있으면 경로와 단어별 문서 목록을 재사용합니다.

`--focus`는 문서명과 절 제목이 명확할 때 짧은 경로로 본문을 반환합니다. 처음 사용할 때 제목별 후보를 SQLite에 묶어 저장하며 원래 제목과 비교해 일치 여부를 확인합니다. 문서가 최대 64개인 하위 폴더는 그 안에서 바로 확인할 수 있습니다. 첫 색인 비용은 반복 조회 시간과 나누어 측정하세요.

기존 Markdown에는 `watch`에도 같은 `--markdown` 경로를 지정합니다. 일반 Markdown과 OKF는 경로가 같아도 색인이 구분됩니다. 편집할 때는 감시 터미널을 계속 열어 두거나 작업 뒤 `--once`로 변경 사항을 확인하세요.

## 의미 검색 켜기

CPU 런타임과 모델이 필요하다. setup은 사용자 설정을 저장하고 누락된 모델을 내려받는다. 처음에는 스레드 두 개로 시작한다. EmbeddingGemma 2는 약 346 MB, Qwen3-Embedding-0.6B는 약 625 MB다. `both`는 차례로 실행하고 코사인 유사도를 평균한다. 다운로드 크기와 실행 중 최대 메모리는 다르다.

```sh
okctx setup --yes --embedding gemma --threads 2 --decision off
okctx search "문서 찾기" --scope project --mode hybrid --rrf --rerank --explain
```

## 같은 조건에서 비교하기

임베딩 대상은 제목과 설명이다. 질의와 검색 범위를 고정하고 정답 순위를 비교한다. 첫 실행과 캐시 재사용 시간은 분리한다. 표준 오류에서 `encoded`와 `reused`를 확인한다. 기본 하이브리드는 점수를 섞고 RRF는 순위를 결합한다(k=60). 재정렬은 상위 32건까지 제목·태그 규칙을 적용한다. 두 모델을 쓰면 지연이 늘 수 있다. `okctx setup --yes --embedding off --decision off`로 키워드 검색으로 돌아가도 다운로드 파일은 남는다.

## 계층형 벡터 검색

검색 범위가 512개 이상이면 HNSW 그래프에서 모델당 최대 후보 수를 결과 수의 8배와 64 중 큰 값으로 정한다. 이 값이 범위의 절반 이상이면 전체를 검색한다. 후보 생성은 8비트 양자화 그래프를 사용하고, 최종 점수는 원본 32비트 벡터로 계산한다. 하이브리드는 BM25 상위 후보를 추가하며 두 모델을 사용하는 경우 두 그래프의 후보를 합친다.

첫 실행에는 그래프 생성 비용이 든다. 다음 검색은 변경된 항목만 교체한다. 추가와 삭제의 합이 현재 문서 수의 25%를 넘거나 강제 갱신하면 그래프를 다시 만든다. 그래프를 사용할 수 없으면 전체 순회로 돌아간다. 근사 검색은 필요한 후보를 놓칠 수 있다. 동일 조건에서 --exact로 비교한다.

```sh
okctx search deploy --mode hybrid --limit 8 --explain
okctx search deploy --mode hybrid --limit 8 --explain --exact
okctx context deploy --mode semantic --exact --explain
```

전수 검색은 모델이 설치된 상태에서 `search`와 `context`에 `--exact`를 붙여 요청한다. 설정이 BM25라면 `--mode semantic` 또는 `--mode hybrid`도 함께 지정한다. 제목이 일치해도 판단 모델과 빠른 경로를 건너뛰고 범위 안의 모든 벡터를 채점한다. `--focus`와는 함께 쓸 수 없다. 추론 실패는 오류로 반환한다. `--limit`은 반환 개수만 제한한다. 최신 파일을 반영하려면 `context`에 `--refresh`도 붙인다.

## 로컬 검색 방식 자동 선택

최신 소스의 `--mode adaptive`는 제목·태그와 정확히 일치하면 BM25를 사용한다. 하이픈, 밑줄, 점, 슬래시가 들어간 식별자는 하이브리드, 나머지 질문은 의미 검색으로 보낸다. 영문 대소문자는 구분하지 않는다. 로컬 모델을 사용할 수 없으면 경고와 함께 BM25로 돌아간다. `--exact`를 추가하면 제목 일치 단축 경로와 BM25 대체를 끄고 모든 벡터를 채점한다. 이 모드를 명시하면 원격 판단 모델을 호출하지 않는다. `--explain`으로 실행 경로를 확인한다.

기본 검색은 그대로 BM25다. `--mode adaptive`는 임베딩을 사용할 수 있게 하므로 설치된 모델을 사용하려는 경우에만 지정한다. 본문 전달량은 [컨텍스트 예산](Context-KO.md)에서 별도로 정한다.

## 처음 색인할 문서 줄이기

로컬 임베딩을 설치한 뒤 `--mode cascade`로 양의 BM25 점수를 받은 문서 중 최대 32개를 골라 코사인 유사도 순으로 정렬한다. 요청한 개수가 더 크면 그 수를 따른다. 최신 SQLite 색인이 있고 폴더 필터가 없으면 context는 후보의 메타데이터만 읽는다. 일치하는 단어가 없으면 결과도 없다. 의역은 semantic이나 hybrid를 사용한다. cascade에 --exact를 추가하면 범위 전체를 코사인으로 평가한다.

## 임베딩 후보 수 제한하기

`--mode staged`는 BM25 상위 8개 후보만 로컬에서 임베딩한다. 8개보다 많이 요청하면 후보 수도 늘어난다. `--limit 1`에서 후보 중 정확히 같은 제목이 하나뿐이면 모델 로딩을 건너뛸 수 있다. staged와 cascade는 검색어와 겹치는 단어가 있어야 한다. 의역 질문에는 설치한 시맨틱 모델을 사용한다.

`--mode remote`는 OpenAI 호환 임베딩 API를 사용해 BM25 후보를 최대 32개까지 재정렬한다. 검색어와 각 후보의 제목·설명을 전송할 수 있어 승인된 자료에만 쓴다. `OKCTX_EMBEDDING_URL`, `OKCTX_EMBEDDING_KEY`를 지정한다. `OKCTX_EMBEDDING_MODEL`은 `embeddinggemma-2`가 기본이고 `qwen3-embedding-0.6b`를 선택할 수 있다. 로컬 추론 환경은 필요 없다. 매 실행 시 명시적으로 선택하며 `--exact`, `--rrf`, `--rerank`와 함께 쓸 수 없다.

원격 벡터는 캐시 폴더의 `remote.sqlite3`에 주소·모델·입력별로 저장한다. 같은 별칭의 모델을 교체하면 `--refresh`를 사용한다. `--decision off`는 라우팅만 끈다. [전송 범위](Decision-KO.md)를 확인한다.

## 원격 재정렬에 보내는 후보 수 정하기

`search`와 `context`에서 `--mode remote`를 직접 지정할 때 `--remote-candidates N`으로 BM25 후보 문서 수를 제한한다. 실행 한 번에만 적용한다. 출력 개수인 `--limit`보다 작게 지정할 수 없다. 기본 출력은 5건, 후보는 32건이다. 입력 벡터가 전부 캐시에 있으면 키 없이 조회할 수 있다.

외부 전송을 허용한 공개 번들과 임베딩 주소·키를 준비했다면 다음 예를 실행할 수 있다.

```sh
okctx context "배포 절차" --scope project --mode remote --remote-candidates 15 --limit 3 --decision off --evidence auto --budget 4096 --explain
```

새 질의 한 개와 문서 15건은 입력 한도 16개인 요청 하나에 들어간다. 후보 32건은 요청이 세 번 필요할 수 있다. 캐시 적중과 중복 입력은 요청량을 줄인다. 질문은 문서 제한에 포함되지 않는다. BM25가 후보에서 제외한 문서는 벡터 재정렬로 복구할 수 없다. 한국어 MIRACL 213문항에서는 15건으로 줄였을 때 순적중 수가 22건 줄었다. 실제 질문으로 먼저 점검한다.

로컬 SQLite 벡터 캐시는 WAL과 NORMAL 동기화 설정을 쓴다. 데이터베이스와 보조 파일은 로컬 저장소에 함께 둔다. 장비가 갑자기 멈추면 최근 벡터가 유실될 수 있고, 복구하는 과정에서 임베딩 요청이 다시 발생할 수 있다. 복사할 때는 실행 중인 스트림을 닫거나 SQLite 백업 API를 쓴다. 별칭에 연결한 모델이 바뀌면 벡터를 갱신한다.

## 로컬 질의 벡터 재사용

로컬 모델마다 SQLite에 질문 벡터를 최대 128개 보관한다. 우선 후보 여덟 칸에서 입력 전체의 지문을 찾는다. 여덟 칸이 모두 차면 같은 모델의 질문 영역에서 같은 지문이나 빈칸을 찾는다. 전체가 찼을 때만 후보 여덟 칸 중 가장 오래된 항목을 교체한다. 문서 벡터는 별도 키를 사용한다. 적중했을 때 쓰기 작업은 발생하지 않는다.

새 질문은 인코딩이 필요할 수 있다. `--explain`으로 `encoded`와 `reused`, 모델 로딩 여부를 확인한다. `--refresh`는 강제 갱신에 쓴다. [측정 방법](Benchmarks-KO.md)에서 첫 실행과 반복 조회를 구분한다.

## 로컬 Qwen 첫 검색

Linux x86-64 소스 빌드는 설치된 Qwen3-Embedding-0.6B 모델에서 [ONNX 외부 데이터 형식](https://onnx.ai/onnx/repo-docs/ExternalData.html)을 활용합니다. 시작할 때 그래프는 메모리에 두고, 큰 바이트 텐서 197개는 원본 파일에서 해당 위치를 참조합니다. 별도 변환 파일이나 상주 서버, 추가 모델 다운로드가 필요하지 않습니다.

인코더가 필요한 질문에 `--explain`을 붙여 확인하세요. 이 방식이 적용되면 `load_ms` 옆에 `source=offsets`가 표시됩니다. 참조 위치와 길이를 포함한 그래프 정보가 고정한 모델과 일치할 때만 이 경로를 사용합니다. [런타임 옵션](https://github.com/microsoft/onnxruntime/blob/main/include/onnxruntime/core/session/onnxruntime_session_options_config_keys.h)으로 모델 폴더를 전달합니다. 설치 스크립트에서 전체 파일의 체크섬을 확인하므로 신뢰하는 모델을 설치하세요.

파일 구조나 실행 환경이 다르거나 런타임에서 지원하지 않으면 기본 로더인 `source=file`을 사용합니다. Gemma도 기본 로더로 엽니다. 같은 스트림에서 세션을 재사용하면 `session=reused`가 표시되고, 필요한 벡터가 이미 있으면 모델을 불러오지 않을 수 있습니다. 새 문서를 인코딩하는 시간은 로딩과 별도로 듭니다.

## 후보 수를 유지하면서 중복 작업 줄이기

색인 문서가 5만 개 이상인 단일 저장소에서 후보가 32개 이하라면 자주 등장하는 단어의 점수 계산을 미룰 수 있다. 점수 상한으로 대상이 좁혀지지 않으면 전체 목록을 사용한다. 스트림에서는 계산 비용이 큰 반복 단어의 목록을 압축해 최대 4MiB까지 저장한다. 색인 리비전이 바뀌면 이전 목록을 재사용하지 않는다. 임베딩 대상 문서 수를 바꾸는 `--remote-candidates`와는 독립적으로 동작한다.

시간과 메모리를 함께 확인한다. [조건별 비교](https://github.com/BAEM1N/okctx/blob/main/bench/results/postings-contrasts.csv)에서는 후보 수가 많을 때 효과가 컸다. 측정한 질문에서 후보 순서와 응답이 일치했다. 주제, 캐시 상태, 폴더 배치에 따라 결과가 달라질 수 있다.

## 고정된 위키를 반복 검색할 때

`--stream --stable-index`는 실험 스냅샷처럼 실행 중에 바뀌지 않는 위키에만 쓴다. 변경을 계속 받는 위키에서는 `--stable-index`를 빼고 일반 스트림을 쓴다. 최초 질문에서 카탈로그를 점검하며 최초 실행 지연은 반복 검색과 따로 측정한다.

- HNSW에서 체크섬을 검증했거나 직접 만든 압축 그래프와 문서 번호 목록을 모델별로 최대 2MiB까지 보관한다. 모델과 범위의 지문, 전체 문서 번호가 같을 때만 재사용한다. 매번 현재 순위 행에 다시 연결한다. `--explain`에서 `hnsw: hit`의 `source=stream`을 확인할 수 있다.
- 재채점 대상 풀이 모델 수를 곱해 1,024개 이하면 SQLite에서 읽고 길이와 정규화를 검증한 문서 벡터를 재사용한다. 벡터 값만 최대 4MiB다. 해시 테이블과 런타임은 별도다. `vectors memory=`는 이번 질문에서 재사용한 문서 벡터 수다.
- 이런 임시 데이터는 스트림이 끝나면 해제된다. `--exact`는 여전히 모든 후보를 비교한다. 질문 벡터와 판단 캐시는 디스크에 별도로 남는다. `--decision-cache-only`의 의미와 한계는 [판단 옵션](Decision-KO.md)에서 확인한다.
