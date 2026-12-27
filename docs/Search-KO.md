# 로컬 검색과 CPU 임베딩 조정

[English](Search.md)

## 검색 대상 고르기

BM25는 제목·태그·경로·유형·설명을 평가한다. 한글은 어절과 겹치는 두 음절 조각을 함께 사용한다. 본문에 있는 정확한 문구는 grep으로 찾는다. 문서마다 첫 일치 줄을 반환하며 ripgrep을 사용할 수 있다.

```sh
okctx search deploy --scope project --mode bm25 --compact
okctx grep "build ID" --scope project --explain
```

## 의미 검색 켜기

CPU 런타임과 모델이 필요하다. setup은 사용자 설정을 저장하고 누락된 모델을 내려받는다. 처음에는 스레드 두 개로 시작한다. EmbeddingGemma 2는 약 346 MB, Qwen3-Embedding-0.6B는 약 625 MB다. `both`는 차례로 실행하고 코사인 유사도를 평균한다. 다운로드 크기와 실행 중 최대 메모리는 다르다.

```sh
okctx setup --yes --embedding gemma --threads 2 --decision off
okctx search "문서 찾기" --scope project --mode hybrid --rrf --rerank --explain
```

## 같은 조건에서 비교하기

임베딩 대상은 제목과 설명이다. 질의와 검색 범위를 고정하고 정답 순위를 비교한다. 첫 실행과 캐시 재사용 시간은 분리한다. 표준 오류에서 `encoded`와 `reused`를 확인한다. 기본 하이브리드는 점수를 섞고 RRF는 순위를 결합한다(k=60). 재정렬은 상위 32건까지 제목·태그 규칙을 적용한다. 두 모델을 쓰면 지연이 늘 수 있다. `okctx setup --yes --embedding off --decision off`로 키워드 검색으로 돌아가도 다운로드 파일은 남는다.
