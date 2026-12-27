# Decision 라우팅과 개인정보 보호

[English](Decision.md)

로컬 SQLite는 라우팅 판단을 최대 1,024건까지 한 시간 동안 재사용한다. 주소, 모델, 질문, 분류 지침을 함께 해시한다. --refresh로 이전 판단을 건너뛴다. 근거 판정과 본문 발췌는 이 캐시에 저장하지 않는다.

## 근거가 충분한지 판단하기

외부 전송이 허용된 자료에만 `okctx context "배포 점검" --scope project --mode bm25 --decision off --evidence jev --limit 3 --budget 4096`을 사용한다. **라우팅을 꺼도 이 옵션은 질문과 첫 번째 Markdown 본문의 앞 1,200자까지 게이트웨이에 보낸다.** jev-latest가 충분하다고 판단한 확률이 0.85 이상이면 첫 문서에서 멈춘다. next로 이어 읽을 수 있다. 비교 질문과 후보가 하나 이하인 경우에는 호출하지 않는다. 키 누락, 잘못된 응답, 4초 시간 초과 시 예산 안에서 나머지 근거도 보낸다. 로컬 작업에는 --evidence auto를 사용한다.

Jev 라우터는 Cargo.lock이나 E0425 같은 단일 파일명·코드를 로컬에서 처리한다. 다른 질의는 단순 키워드, 일반 개념, 고유명사와 관계가 함께 필요한 질문으로 나눈다. 단일 사실도 하이브리드 검색이 필요할 수 있다. --explain으로 선택 경로와 확률을 확인한다. 확률이 정답을 보장하지는 않는다.

## 질의를 보내도 되는지 판단하기

비공개 작업에는 `okctx context deploy --scope project --decision off`를 쓴다. 로컬에서 문서 ID, 간단한 인사, 일부 파일명과 목록 요청을 처리한다. 제목이나 태그가 정확히 일치하면 원격 호출을 생략할 수 있다. 검색 모드를 직접 지정해도 원격 분류를 건너뛴다.

## 신뢰하는 게이트웨이 시험하기

비밀 관리 도구를 통해 `LITELLM_BASE_URL`과 `LITELLM_API_KEY`를 설정한다. 신뢰하는 HTTPS 주소를 사용한다. 아래 명령은 전송 가능한 공개 질의로만 실행한다. 게이트웨이에 검색어와 분류 질문이 전달되며 기록되거나 다른 제공자로 전달될 수 있다. 문서 본문을 검색어에 복사하면 그 부분도 전송된다.

```sh
okctx decide "git merge" --decision jev
okctx context "release checks" --scope project --decision jev --explain
```

Jev는 `/v1/systemone`을 사용한다. openai·gemini·custom은 LiteLLM 호환 `/v1/decisions` 경로가 필요하다. 등록된 별칭은 `--decision-model`로 지정한다. 별도 판단 명령 decide는 제공자를 설정하지 않았을 때 Jev를 기본 호출할 수 있다.

## 판단 기록 읽기

`source`에서 live, cache, fallback, off를 확인한다. 기본 제한 시간은 2500ms다. 선택 확률이 0.75 미만이면 설정한 검색 모드를 유지한다. 단일 문서라는 판단의 확률이 충분히 높으면 기본 후보 수를 5개에서 3개로 줄일 수 있다. 명시한 제한이 우선한다. 판단 시간에는 검색과 임베딩 시간이 포함되지 않는다.
