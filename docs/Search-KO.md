# 로컬 검색과 CPU 임베딩 조정

[English](Search.md)

## 검색 대상 고르기

BM25는 제목·태그·경로·유형·설명을 평가한다. 한글은 어절과 겹치는 두 음절 조각을 함께 사용한다. 본문에 있는 정확한 문구는 grep으로 찾는다. 문서마다 첫 일치 줄을 반환하며 ripgrep을 사용할 수 있다.

```sh
okctx search deploy --scope project --mode bm25 --compact
okctx grep "build ID" --scope project --explain
```

## 본문 검색 엔진

기본 `auto`는 대상이 256개 이하면 ripgrep을 시도하고, 더 많으면 Rust로 직접 읽는다. `--engine rust`와 `--engine rg`로 비교한다. rg가 없으면 Rust를 사용한다. 후보의 마크다운 본문에서 일치 줄을 확인한다.

반복 검색은 `okctx grep "배포 확인" --engine indexed --explain`으로 시험한다. 첫 검색은 해당 범위를 읽고 문서당 512바이트의 필터를 SQLite에 저장한다. UTF-8 3바이트 미만은 필터를 건너뛴다. 외부 편집은 최대 60초 늦게 반영될 수 있으므로 즉시 확인하려면 `--refresh`를 붙인다. `okctx setup --grep-index on`으로 기본 사용을 켠다. 끄더라도 기존 필터는 남는다.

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
