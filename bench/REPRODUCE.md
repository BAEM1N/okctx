# Reproduce the paired measurements

[English results](README.md) · [한국어 결과](README.ko.md) · [Metric definitions](../docs/Benchmarks.md)

CSV paths shown as `code` are relative to `bench/` in the [benchmark data ZIP](https://github.com/BAEM1N/okctx/releases/download/v0.4.0/okctx-benchmarks-20261230.zip).

Run these Bash examples from the repository root. They write under `target/`. Choose new output paths for each run and leave the source wiki unchanged. The CPU scripts that read peak RSS use Linux. No secret belongs in a script, command line or results file.

저장소 루트에서 실행합니다. 예시의 출력 경로는 `target/` 하위입니다. 새 경로에 기록하고 실험 중에는 입력 위키를 변경하지 마세요. 최대 메모리 측정은 Linux 기준입니다. 키는 비밀값 관리 도구를 통해 주입하세요. **네트워크와 유료 모델이 필요한 절은 아래에서 구분합니다.**

## 1. Data and binaries · 데이터와 실행 파일

Use [KorQuAD v1.0 dev and MuSiQue answerable dev](QA.md#reproduce) and [MIRACL Korean dev](SCALE.md#repeat-the-comparison) under their respective terms. Keep labels, questions and credentials outside the searchable directory. Place the first two files at the locations below. The first 140 KorQuAD examples served as development data. `qa_split.py` selects 460 more questions while excluding those examples and their gold paragraphs. The 964-page corpus stays fixed.

첫 실험 140문항과 해당 정답 문단을 제외하고 115개 글에서 460문항을 선택합니다. 검색 대상 문단 964개는 동일하게 유지합니다. 로컬 비교에는 설치 가이드의 두 임베딩 모델과 CPU 런타임이 필요합니다. [설치 가이드](../INSTALL.ko.md) · [Installation](../INSTALL.md)

```sh
set -eu
mkdir -p target
python -m pip install tokenizers==0.22.2 blake3==1.0.6
python -m unittest discover -s bench -p 'test*.py'
cargo build --release --locked
exe="$PWD/target/release/okctx"
TOKENIZER="${OKCTX_MODELS:-$HOME/.okctx/models}/qwen/tokenizer.json"
test -f "$TOKENIZER"
test -e target/release/okctx-runtime/libonnxruntime.so
echo '25ffeb51e6c51ec02c071b60a10188e10005c144110f0d876b26079d80a35bdf  target/korquad.json' | sha256sum -c -
echo '15fa63794d18a94ce12411aca6e2327e65b6e83b0b1490efab3f1962e48abf3b  target/musique_ans_v1.0_dev.jsonl' | sha256sum -c -
python bench/qa_fixture.py target/korquad.json target/corpus
wiki="$PWD/target/corpus/wiki"
labels="$PWD/target/held/questions.json"
python bench/qa_split.py target/korquad.json target/corpus/questions.json "$labels"
ln -s "$wiki" target/held/wiki
python bench/paired_scale.py "$wiki" "$labels" "$TOKENIZER" target/local --exe "$exe" --arms bm25_first bm25_all --stable-index --budget 4096
python bench/paired_scale.py "$wiki" "$labels" "$TOKENIZER" target/cpu --exe "$exe" --arms staged_auto --stable-index --budget 4096
```

The original before/after builds were incremental source snapshots. To isolate each mechanism on the current revision, `paired_control.py` creates a separate source copy with the requested optimization disabled. This reproduces the contrast without requiring archived binaries. Compiling the controls may report unused code. Keep the runtime folder next to each binary.

아래 명령은 현재 소스를 별도 폴더에 복사한 뒤 비교할 기능만 끕니다. 기록 당시의 중간 빌드와 바이너리 해시가 달라질 수 있습니다. 모든 명령은 같은 버전의 런타임을 사용합니다.

```sh
control() {
  id=$1
  shift
  path="$PWD/target/control-$id"
  python bench/paired_control.py "$path" --disable "$@"
  (cd "$path" && sha256sum -c sources.sha256 && cargo build --locked --release --target-dir "$path/build")
  ln -s "$PWD/target/release/okctx-runtime" "$path/build/release/okctx-runtime"
}
control file loader overflow hot-vectors
control direct loader query-cache hot-vectors
control reread passages
file="$PWD/target/control-file/build/release/okctx"
direct="$PWD/target/control-direct/build/release/okctx"
reread="$PWD/target/control-reread/build/release/okctx"
```

## 2. Local CPU · 로컬 임베딩

Test the Qwen offset path on Linux x86-64 with the pinned model. The first condition starts each process with empty document and query vectors. `--warm-docs` runs an untimed preparation for each case, then clears only query slots. Both include startup and run on an OS with an available file cache. Keep background load, thread count and hardware stable. CPU, runtime and filesystem can all change the results.

로더 실험은 질문마다 프로세스를 다시 실행합니다. 반복 검색 실험은 같은 질문 목록을 새 스트림에서 다시 실행합니다. 미리 채운 질문은 측정 대상과 겹치지 않습니다. Qwen의 반복 검색 비교에서는 양쪽 모두 기존 로더를 씁니다.

```sh
python bench/paired_startup.py "$file" "$exe" "$wiki" "$labels" target/local/cache target/first.csv --model qwen --require-offsets --seed 462172 --n 24
python bench/paired_startup.py "$file" "$exe" "$wiki" "$labels" target/local/cache target/ready.csv --model qwen --require-offsets --seed 462173 --n 24 --warm-docs
python bench/paired_summary.py startup target/startup.csv target/first.csv target/ready.csv

db=target/cpu/cache/search.sqlite3
reuse() {
  out=$1
  shift
  python bench/paired_reuse.py "$direct" "$file" "$wiki" "$labels" "$db" "$out" "$@"
}
reuse target/gemma.csv --model gemma --seed 781553 --count 64 --rounds 4
reuse target/gemma-aged.csv --model gemma --seed 490129 --prefill 256 --count 64 --rounds 2
reuse target/qwen.csv --model qwen --seed 20261229 --count 32 --rounds 2 --cold-docs
python bench/paired_summary.py reuse target/reuse.csv target/gemma.csv target/gemma-aged.csv target/qwen.csv
```

## 3. Evidence from links · 여러 문서의 근거

Use one MuSiQue file for all ten cohorts. Rotate the order of the three timing conditions. Score unique labels once. The two cap variants use exactly the same input paragraphs and inferred links.

같은 코호트 안에서 최대 5개 본문을 반환합니다. 실행 순서를 바꿔 세 번 재도 측정 문항 수는 한 번만 셉니다. 문서의 다른 제목을 언급한 위치로 링크를 만들며 정답 라벨은 이 과정에 쓰지 않습니다.

```sh
mu=target/musique_ans_v1.0_dev.jsonl
for i in 0 1 2; do
  python bench/paired_links.py "target/links$i" "target/metrics$i" --run --before "$reread" --after "$exe" --source "$mu" --tokenizer "$TOKENIZER" --rotate "$i"
done
python bench/paired_summary.py links target/links.csv target/metrics0 target/metrics1 target/metrics2
mkdir target/linkcaps
for i in {0..9}; do
  for n in 1 2; do
    python bench/qa_links.py "$mu" "$exe" "$TOKENIZER" "target/linkcaps/$i-n$n.csv" --cohort "$i" --depth 1 --link-seeds 2 --link-limit "$n"
  done
done
python bench/paired_link_caps.py target/links0 target/linkcaps target/link-limits.csv
```

## 4. Live retrieval · 네트워크 호출

**Paid, opt-in.** Use only approved public fixtures. Set `OKCTX_EMBEDDING_URL`, `OKCTX_EMBEDDING_KEY`, `OKCTX_EMBEDDING_MODEL=embeddinggemma-2`, `LITELLM_BASE_URL` and `LITELLM_API_KEY` through a trusted environment. See [embedding setup](../docs/Search.md) and [decision setup](../docs/Decision.md). The provider must serve the expected model aliases. Run the first command once to prepare candidate document embeddings. The second command clones the SQLite databases, deletes cached decisions and removes the relevant query vector before each request. It checks for exactly one miss. Additional misses mean the document catalog is incomplete.

**이 절부터 유료 호출이 발생할 수 있습니다.** 공개 질문과 허용된 근거만 사용하세요. 순서가 섞이도록 세 조건을 순환합니다. 문서는 미리 임베딩합니다. 두 번째 명령의 대기 간격은 요청 시간에서 제외합니다. 이어 읽기는 응답의 ID와 실제 파일 내용이 같은지 검사합니다.

```sh
export OKCTX_EMBEDDING_MODEL=embeddinggemma-2
python bench/paired_scale.py "$wiki" "$labels" "$TOKENIZER" target/memo --exe "$exe" --arms remote_auto remote_cautious --budget 4096 --stable-index --allow-network
python bench/paired_fresh.py "$exe" "$wiki" "$labels" "$TOKENIZER" target/memo/cache target/qa.csv --pause 2.18 --budget 4096 --minimum 2048 --allow-network
python bench/paired_summary.py fresh target/qa-first.csv target/qa.csv
for policy in auto gated minimum; do
  python bench/paired_resolve.py target/held "$exe" "$TOKENIZER" target/qa.csv "target/resolved/$policy.csv" --arm "$policy"
done
```

For XL, substitute the MIRACL wiki and the directory containing `topics.tsv` and `qrels.tsv`. Use a different cache directory and output name. Report the first page only. The KorQuAD resolver requires a single section per file. For an exact-token budget, pass `--exact-budget` to both `paired_scale.py` and `paired_resolve.py`.

## 5. Live answers · 유료 답변 생성

Use an isolated omp profile configured for the expected DeepSeek model. The first two commands generate the requests and check how many are missing. Add `--live` to the relevant Python command to authorize generation. After generation run `python bench/paired_report.py target/answers target/answer-report`. Do not share provider logs, generated text or source files through the result directory.

같은 질문과 본문을 묶을 때 모델, 문항, 본문 순서까지 확인합니다. 아래 명령은 `--live`를 붙여야 답변을 생성합니다. 마지막 명령은 기존 답변이 같아도 새로 생성한 쌍을 분석합니다.

```sh
model="${OMP_MODEL:?Set OMP_MODEL to your DeepSeek V4.1 Flash Eco profile at xhigh}"
python bench/paired_answers.py target/held target/answers fresh_auto=target/resolved/auto.csv fresh_gated=target/resolved/gated.csv fresh_minimum=target/resolved/minimum.csv --model "$model"
python bench/paired_regenerate.py target/held target/resolved/gated.csv target/resolved/minimum.csv target/repeats --model "$model" --rounds 3 --seed 485121
# Run after the opted-in repeat calls finish.
python bench/paired_variation.py target/repeats/responses.csv target/variation.csv
```

The published repeat test used the **cached-query** Jev comparison. That run changed 40 prompts. For that design, run `paired_scale.py` with `--arms remote_gated --budget 4096 --stable-index --allow-network` in two independent copies of the prepared catalog, adding `--judge-min-savings 2048` to the second. Resolve both CSVs, then pass the two resolved files to `paired_regenerate.py`. The commands above use the **fresh-query** inputs, for which a live run can change the number of differing prompts. Keep `--rounds`, seed, input order and model fixed to resume a checkpoint.

기록된 반복 실험은 질문 벡터를 캐시한 조건에서 입력이 달라진 40문항과 같은 입력 40문항을 사용했습니다. 새 질문 벡터 조건에서 달라지는 입력 수는 실제 모델 응답에 따라 달라집니다. 중간 결과에서 이어갈 때는 입력 파일과 순서, 모델, 난수 시드와 반복 횟수를 유지하세요.

## 6. Cross-check the result tables · 결과표 검산

The offline join below checks the model profile, prompt digest, ordered document bytes, question, costs, and candidate rank against the completed answer run. Use the same names and files passed to `paired_answers.py`. The `fresh_` and `memo_` prefixes identify new or reused server query vectors. Other rows are marked `prior`. The rate tuple gives USD per million input, cache-read, cache-write and output tokens in that order. Omit the tuple to leave the cost column blank.

모델 프로필과 질문별 본문 순서, 순위, 사용량이 맞아야 결과표가 생성됩니다. 앞선 답변 실행에 전달한 이름과 입력 파일을 그대로 사용하세요. 아래 단가는 실험 당시 관찰치입니다. `--compare`에는 먼저 차이를 계산할 조건을, 그다음 기준 조건을 적습니다.

```sh
python bench/paired_matrix.py target/held target/answers target/checked \
  fresh_auto=target/resolved/auto.csv fresh_gated=target/resolved/gated.csv fresh_minimum=target/resolved/minimum.csv \
  --model "$model" --rates 0.03 0.0006 0 0.12 --compare fresh_minimum fresh_gated
(cd bench/results && sha256sum -c SHA256SUMS)
```

For all 12 arms, generate the following resolved CSV files first. Keep caches separate across model aliases. Supply all twelve `name=file.csv` arguments to both answer and matrix commands, using a fresh output folder for each run.

| Output name | Input to resolve | Query and document state |
|---|---|---|
| `bm25_first`, `bm25_all` | `target/local/results/bm25_{first,all}.csv` | SQLite only |
| `staged_auto` | `target/cpu/results/staged_auto.csv` | Local Gemma with a populated document cache |
| `qwen_all`, `qwen_auto` | `remote_all`, `remote_auto` | Qwen3-Embedding-0.6B, prepared vectors |
| `gemma_all`, `gemma_cautious` | `remote_all`, `remote_cautious` | EmbeddingGemma-2, prepared vectors |
| `memo_gated`, `memo_minimum` | Independent `remote_gated` runs from §5 | Existing query vectors, no saved judgments |
| `fresh_auto`, `fresh_gated`, `fresh_minimum` | The three `target/resolved/*.csv` files from §4 | One query embedding per request |

Use [the hosted setup](FOLLOWUP.md#opt-in-network-runs) with `--budget 4096`. Call `paired_resolve.py` on each single-method CSV without `--arm`. The earlier measurements pooled results from several dates and cache states. The new commands can reproduce the design. Remote generations, latency and billed amounts vary between runs.

전체 12개 조건을 다시 측정할 때는 먼저 위 표의 입력을 만듭니다. 모델별로 다른 캐시 경로를 사용하고 단일 조건 CSV에는 `--arm`을 빼세요. `fresh_`와 `memo_` 접두사는 질문 벡터 상태를 나타냅니다. 실행 날짜와 캐시 상태에 따라 시간, 생성 답변, 요금은 바뀔 수 있습니다.

## 7. Independent answers for every policy · 조건마다 새로 답변 생성

Use the public KorQuAD fixture from step 1, the completed document cache from step 4 and the same omp model profile as in step 5. With three policies and 460 questions this requests 1,380 **new** answers even when the input texts match. Give the generator its own `OKCTX_BENCH_OMP_KEY` in the environment if the gateway requires a separate credential. The scripts never need a key on the command line.

1절에서 만든 문단과 질문, 4절의 문서 벡터, 5절의 omp 모델 설정을 사용합니다. 먼저 실행 계획을 확인하세요. 승인한 공개 자료와 비용 범위에서만 두 번째 명령을 실행하세요. 모든 질문에 대해 조건별로 새로 생성하므로 동일 입력의 답변 변동도 드러납니다.

```sh
set -- "$exe" target/held "$TOKENIZER" target/memo/cache target/pipeline \
  --model "$model" --budget 4096 --minimum 2048 --pause 2.18 --seed 1229460
python bench/paired_pipeline.py "$@"
python bench/paired_pipeline.py "$@" --live
python bench/paired_pipeline_report.py target/pipeline target/held target/pipeline-summary \
  --rates 0.03 0.0006 0 0.12
```

Each question gets the three policies in one of six orders. The order rotates through the shuffled questions. Complete an interrupted run with `--live --resume` and the same inputs, executable, profile, parameters and cache. Stop the previous writer first. The report checks completion, order, delivery, rank and input hashes. It writes `pipeline.csv` and `pipeline-contrasts.csv`. For paired uncertainty it resamples articles with replacement 10,000 times.

질문 순서를 섞고 조건 3개의 여섯 가지 순서를 순환합니다. 중단 후에는 앞선 프로세스가 끝났는지 확인하고 같은 실행 파일, 설정, 입력과 캐시로 `--live --resume`을 사용하세요. 검색 시점부터 후속 열람과 생성이 끝날 때까지의 시간을 잽니다. 요청 사이에 둔 대기는 제외합니다. 비용 추정에는 사용량이 반환된 생성 응답만 들어갑니다. 실제 청구액과 대조할 때는 재시도와 쿼리 임베딩, 판단 요청도 확인하세요.

## 8. When does a judge pay for itself? · 판단 비용까지 비교하기

Use a single checked method matrix and a **meter delta for just the chosen policies**. The reference must have zero judgment calls. The two sample policies use prepared document and query vectors and make fresh judgments. The answer model’s usage comes from the shared-input replay. This calculation runs offline.

하나의 검증된 결과 표와 선택한 조건에서만 발생한 판단 비용을 사용합니다. 같은 로컬 점수 기준을 쓰는 `cautious`를 기준으로 삼습니다. 예시의 두 조건은 저장한 질문 벡터를 재사용하고 판단만 새로 요청했습니다. 생성 사용량은 같은 입력에 답변을 공유한 표에서 가져옵니다.

```sh
python bench/paired_value.py bench/results/qa-methods.csv target/judge-value.csv \
  --reference gemma_cautious --policies memo_gated memo_minimum \
  --rates 0.03 0.0006 0 0.12 --judge-calls 118 --judge-usd 0.003730734
```

Subtract the cost of generation from the reference for each policy. Dividing this saving by the number of judgments gives a break-even fee per call. A blank threshold means generation already costs more. A negative net saving means the judge raised the estimated total. A pooled meter cannot identify individual fees, so only the pooled row includes the charge. Use your own rates and call counts. The 460 questions are repeated across policies.

각 조건의 생성 비용을 기준에서 빼고, 남은 금액을 판단 횟수로 나누면 비용을 회수할 수 있는 호출당 단가가 됩니다. 생성 비용이 이미 더 크면 손익분기 단가를 비웁니다. 순절감액이 음수면 합계 비용은 늘었습니다. 두 조건을 함께 계측한 금액은 합계 행에서 한 번만 뺍니다. 두 조건 모두 같은 460문항을 사용했습니다. 실행할 때는 측정한 횟수와 자신의 단가를 넣으세요.

The omp runners used for short answers and focused lookups wait for the agent to exit. The benchmark imposes no elapsed-time limit on generation. Gateway and model errors are still possible. Keep the partial results to resume an interrupted run.

단답과 초점 검색 실험의 omp 실행기는 에이전트가 종료될 때까지 기다립니다. 벤치마크에서 생성 시간 제한을 두지 않습니다. 공급자나 모델에서 오류를 반환할 수 있으므로 재개할 때는 기존 결과를 보존하세요.

## 9. Reuse a connection · 모델 연결 재사용

This offline fixture requires two release binaries and Python. The primary control changes one setting on a temporary copy of the same sources. Leave your working tree intact. Set up the build environment from section 1 first. Assumes a Unix shell.

같은 소스의 임시 복사본에서 유휴 연결 상한만 0으로 바꿔 대조군을 만든다. 1절의 빌드 환경을 먼저 준비한다. 다음 명령은 Unix 셸 기준이며 유료 요청을 보내지 않는다.

```sh
set -eu
D=$(mktemp -d)
mkdir "$D/source"
cp -R src Cargo.toml Cargo.lock GUIDE.md "$D/source/"
cargo build --release --locked
cp "${CARGO_TARGET_DIR:-target}/release/okctx" "$D/pooled"
python - "$D/source/src/decision.rs" <<'PY'
from pathlib import Path
import sys
p = Path(sys.argv[1])
s = p.read_text()
assert s.count(".max_idle_connections(2)") == 1
p.write_text(s.replace(".max_idle_connections(2)", ".max_idle_connections(0)"))
PY
cargo build --locked --release --manifest-path "$D/source/Cargo.toml" --target-dir "$D/target"
python bench/paired_connections.py "$D/target/release/okctx" "$D/pooled" "$D/serial.csv" --rounds 24 --queries 40
python bench/paired_connections.py "$D/target/release/okctx" "$D/pooled" "$D/threaded.csv" --rounds 24 --queries 40 --threaded
```

Compare your output with single-worker (`results/connections-control.csv`) and thread-per-connection (`results/connections-control-threaded.csv`) runs. Other CSVs in the [table](README.md) retain the initial comparison against the previous client which built an agent per HTTP call. The mock gateway enforces independent authorization per route. Loopback HTTP/1.1, no TLS. Alternate the arms to balance process order. Within each run, use a clean cache and one process for the entire query stream. The mock requires no model weights or service key.

단일 서버(`results/connections-control.csv`)와 연결마다 스레드를 만드는 서버(`results/connections-control-threaded.csv`) 결과를 각각 확인한다. [초기 결과](README.ko.md)는 요청마다 HTTP 클라이언트를 만들던 이전 버전과 비교했다. 모의 게이트웨이가 경로별 키를 확인한다. 매 실행은 독립 캐시와 단일 프로세스를 사용한다. 실제 모델이나 서비스 키는 필요 없다.

The paired answer and agent runners wait for responses. For an existing trusted CLI configuration use `--no-model-timeout` or set `OKCTX_NO_MODEL_TIMEOUT=1` for that process. A provider can still end a request. Keep unfinished or failed trials in the log.

답변 및 에이전트 실행기는 모델 응답을 기다린다. 기존에 신뢰하는 CLI 설정에서는 `--no-model-timeout` 또는 실행 프로세스에서 `OKCTX_NO_MODEL_TIMEOUT=1`을 쓴다. 서버가 요청을 종료할 수 있다. 미완료와 실패도 기록한다.

## 10. Check remote vector handling · 원격 벡터 처리

The following measurements run entirely on a loopback fixture. Set `exe` to a release build. Each control goes in a fresh directory, outside the source tree. The combined control disables direct vector decoding and WAL. The second keeps decoding and disables WAL. Both use the same gateway connection pool as the measured binary. For section 9, `--disable pool` also generates the zero-idle control.

아래 실험은 로컬 모의 서버에서 실행한다. `exe`는 릴리스 빌드다. 첫 대조군은 벡터 직접 해석과 WAL을 함께 비활성화한다. 둘째는 WAL만 비활성화한다. 두 대조군의 연결 재사용은 유지된다. 9절 대조군은 `--disable pool`로도 만들 수 있다.

```sh
set -eu
C=$(mktemp -d)
python bench/paired_control.py "$C/both" --disable remote-decode remote-wal
python bench/paired_control.py "$C/typed" --disable remote-wal
for name in both typed; do
  cargo build --release --locked --manifest-path "$C/$name/Cargo.toml" --target-dir "$C/build"
  cp "$C/build/release/okctx" "$C/$name/okctx"
done
python bench/paired_embeddings.py "$C/both/okctx" "$C/typed/okctx" "$C/decode.csv" --rounds 24
python bench/paired_embeddings.py "$C/typed/okctx" "$exe" "$C/journal.csv" --rounds 24
python bench/paired_embeddings.py "$C/both/okctx" "$exe" "$C/end.csv" --rounds 24
```

The first two published CSVs record response times only. The combined run also records exit, peak memory and Linux I/O counters. Open bytes include the write-ahead log and shared memory at the end of the stream. Scheduled writes come from `/proc/PID/io` before exit and exclude the final checkpoint. The elapsed metric includes process startup, requests, verification during the stream and shutdown.

초기 두 표는 응답 시간만 측정했다. 통합 실험은 종료와 최대 메모리, Linux I/O도 기록한다. 실행 중 파일 크기는 마지막 응답 직후의 WAL과 공유 메모리를 포함한다. 종료 전 프로세스가 예약한 쓰기에는 마지막 체크포인트가 포함되지 않는다. 총 경과 시간은 프로세스 시작, 스트림 처리 중 검산과 종료를 포함한다.

## 11. Cap candidates · 재정렬 후보 수

Use a complete, disposable copy of the same cache used for section 4. Keep `OKCTX_EMBEDDING_URL` set to the original endpoint for matching digests. The runner strips API credentials, never enables routing, and fails on a missing vector. A partial source cache must be completed separately using an authorized run. The cache must cover the same absolute bundle path.

4절에 사용한 데이터베이스의 완전한 사본을 쓴다. `OKCTX_EMBEDDING_URL`은 해시를 재현할 때 필요하다. 실행기는 키를 하위 프로세스에서 제거하고 라우팅을 끈다. 캐시가 불완전하면 중단한다. 원본과 동일한 번들 절대 경로를 써야 한다.

```sh
python bench/paired_candidates.py "$exe" "$wiki" "$labels" "$TOKENIZER" "$catalog" "$C/caps" --series qa
python bench/paired_reference.py "$previous" "$wiki" "$labels" "$TOKENIZER" "$catalog" "$C/caps/pairs.csv" "$live_auto" "$C/check" --series qa
```

For XL set `--series xl` on both commands, use the MIRACL wiki and the directory holding `topics.tsv` and `qrels.tsv`, and choose fresh output folders. `previous` is a release executable with remote mode before the cap. `live_auto` is the CSV from `paired_fresh.py` with one final auto record per question. The second command requires all default outputs to match on identical stored vectors. It reports differences against fresh embeddings separately. Upper bounds assume every document and query is distinct and uncached, with up to 16 inputs per call. Timings include tracing and exclude token counting.

XL은 두 명령에서 `--series xl`을 쓰고 MIRACL 위키, `topics.tsv`와 `qrels.tsv`가 있는 폴더, 별도의 출력 경로를 지정한다. `previous`는 후보 제한 도입 전 원격 모드를 지원하는 실행 파일이다. `live_auto`는 문항마다 auto 결과 한 행이 남은 `paired_fresh.py`의 출력이다. 저장된 벡터가 같을 때 기본 결과가 일치해야 한다. 새로 임베딩한 결과와의 차이는 별도로 집계한다. 요청 수 상한은 중복과 캐시 적중이 없고 묶음당 입력이 16개라는 가정이다. 측정 시간에는 진단 출력이 포함되고 토큰 계산은 빠진다.

## 12. Keep the same candidate count · 후보 개수 고정

Start with section 1. Use the Korean MIRACL workspace and label directory from section 11. Point `workspace` at a disposable copy that contains `cache/search.sqlite3` and the original, fully populated vector cache. Keep the original `OKCTX_EMBEDDING_URL` for the cache key. The runner removes credentials and treats a missing vector or fallback as a failure. Block outbound network access during replay. The control restores the older top-8 pruning threshold and disables reuse of compressed lists. It leaves the rest of the scorer intact.

1절 환경에서 시작한다. 11절의 한국어 MIRACL 위키와 레이블 경로를 사용한다. `workspace`에는 `cache/search.sqlite3` 및 벡터가 모두 채워진 원본 캐시의 별도 사본을 지정한다. 해시 계산을 위해 기존 `OKCTX_EMBEDDING_URL`만 유지한다. 실행기는 인증 정보를 제외하며 누락된 벡터나 대체 경로를 실패로 처리한다. 재생 시 외부 통신을 차단한다. 대조군은 기존 상위 8개까지의 가지치기만 사용하며 압축 목록을 재사용하지 않는다.

```sh
set -eu
C=$(mktemp -d)
python bench/paired_control.py "$C/old" --disable shortlist-window
cargo build --release --locked --manifest-path "$C/old/Cargo.toml"
before="$C/old/target/release/okctx"
for pair in remote-32 bm25-3 bm25-32; do
  mode=${pair%-*}
  cap=${pair#*-}
  for order in first second; do
    opts=()
    if [ "$order" = second ]; then opts=(--after-first); fi
    python bench/paired_postings.py "$before" "$exe" "$wiki" "$labels" "$workspace" "$C/$pair-$order" \
      --policy "$mode" --limit "$cap" --rounds 3 "${opts[@]}"
  done
done
python bench/paired_postings_summary.py "$C/result" \
  --pair "$C/remote-32-first" "$C/remote-32-second" \
  --pair "$C/bm25-3-first" "$C/bm25-3-second" \
  --pair "$C/bm25-32-first" "$C/bm25-32-second"
```

The trial checks 213 topic IDs in each pass, identical wire bytes and the ordered BM25 diagnostic lines. The summary requires matched inputs and opposite positions. Repeated timing samples share topics and processes. Count 213 unique questions, never 1,278 independent relevance labels.

회차별 질문 213개와 응답 바이트, BM25 진단 행의 순서를 대조한다. 집계할 때 두 실행의 질문과 역순 배치도 확인한다. 반복값은 같은 질문과 프로세스를 공유하므로 고유 질문 수는 213이다.

## 13. First tree page · 폴더 첫 페이지

Use `wiki` and a separate `workspace/cache/search.sqlite3` for each size. The wiki root must match the path indexed in that catalog. The control bypasses paging in the context command and builds the full result list first. Allow memory for that control. It used about 1.42 GiB at 1,486,752 documents, excluding catalog preparation.

규모마다 `wiki`와 별도 `workspace/cache/search.sqlite3`를 준비한다. 위키 루트는 색인 생성 시 사용한 경로와 일치해야 한다. 대조군은 context에서 전체 항목을 읽고 나중에 페이지를 자른다. 최대 규모에서는 색인 준비를 제외해도 대조군에 약 1.42GiB가 필요했다.

```sh
C=$(mktemp -d)
python bench/paired_control.py "$C/walk" --disable tree-page
cargo build --release --locked --manifest-path "$C/walk/Cargo.toml"
python bench/paired_tree.py "$C/walk/target/release/okctx" "$exe" "$wiki" "$workspace" "$C/page" --orders 2 --rounds 5
```

Repeat for 1,000, 10,000, 100,000, 500,000 and 1,486,752 documents. Each run writes `tree.csv` and `tree-summary.csv`. Keep one header when concatenating the five sets. The reported warm median excludes repeat 0. Peak RSS uses Linux `VmHWM` and includes process initialization. Initial file checks run separately. The eight-row limit and 512-byte budget are fixed. Recreate the chart with `python bench/paired_tree_chart.py` in a disposable checkout containing the combined summary in `bench/results/`.

문서 수 1천, 1만, 10만, 50만, 148만 6,752에서 각각 실행한다. 생성된 두 CSV는 파일별로 헤더를 한 번만 남기고 합친다. 반복 중앙값에서 회차 0은 제외한다. 최대 메모리는 Linux `VmHWM`이며 프로세스 초기화도 포함한다. 시작 전 파일 검사는 별도로 실행한다. 상한은 8행, 512바이트다. 차트를 다시 만들려면 작업 사본의 `bench/results/`에 합친 요약을 놓고 `python bench/paired_tree_chart.py`를 실행한다.

## 14. Fill all 128 query slots · 질문 캐시 충돌

Use the section 1 control function. The control stops at the first eight probes. The treatment looks for the same digest or a free slot within the model's 128 query keys when those eight slots are occupied. Two seeds alternate the executable order. Precompute the Gemma document vectors as in section 2. Each pass starts a new CLI stream. Compare 128 and 144 distinct questions separately. An empty query cache and a repeated query set answer different questions.

1절의 제어 빌드와 2절의 로컬 카탈로그를 사용합니다. 모델과 문서 벡터는 유지합니다. 조건마다 질문 캐시를 비우고 같은 순서로 두 번 실행합니다. 각 질문의 JSON 해시가 다르면 비교를 중지합니다. 처음과 반복 실행의 합계 시간을 따로 봅니다.

```sh
control eight overflow hot-vectors
control fullcache hot-vectors
fullcache="$PWD/target/control-fullcache/build/release/okctx"
eight="$PWD/target/control-eight/build/release/okctx"
for n in 128 144
do
  python bench/paired_reuse.py "$eight" "$fullcache" "$wiki" "$labels" target/cpu/cache/search.sqlite3 "target/overflow$n.csv" --model gemma --seed 20261229 --count "$n" --rounds 2
done
python bench/paired_summary.py reuse target/overflow.csv target/overflow128.csv target/overflow144.csv
```

## 15. Route the same questions · 같은 문항으로 라우팅 비교

**Paid when using `--live`.** Use the public 460-question sample from section 1. Read its local file hash first. Configure the trusted gateway as in section 4. Only the approved question and classification prompt go to Jev. Keep document embeddings local. BM25, adaptive, semantic, hybrid and the router run in rotating order. Each arm has its own catalog copy with empty query slots. The next two steps read the live decision cache, discard old query vectors and remove credentials from the child environment. They need the same base URL and must run within the one-hour validity window. Missing decisions are errors. Keep caches and traces private.

`--live`는 유료입니다. 공개 460문항만 사용합니다. 로컬 Gemma 문서 벡터를 준비하고 후보 세 개, 자동 읽기와 4,096바이트 예산을 고정합니다. 근거 본문이 안 들어가면 ID로 이어 읽는 시간도 잽니다. 재생 두 건은 실시간 실험이 끝나면 곧바로 수행합니다. 질문 벡터를 비운 재생과 창별 재사용을 구분합니다. 뒤의 검증 명령은 저장된 행만 읽습니다.

```sh
# Build before starting the decision cache clock. Section 17 uses this control too.
control prepage graph-page hot-vectors
prepage="$PWD/target/control-prepage/build/release/okctx"
qhash=$(sha256sum "$labels" | cut -d' ' -f1)
base=target/cpu/cache/search.sqlite3
# Review the fixture and gateway first. This is the paid routing step.
python bench/paired_routes.py "$exe" target/held "$TOKENIZER" "$base" target/route-live --sha256 "$qhash" --live
live_db=target/route-live/live/cache/search.sqlite3
python bench/paired_routes.py "$exe" target/held "$TOKENIZER" "$base" target/route-memo --sha256 "$qhash" --replay "$live_db"
python bench/paired_route_blocks.py "$prepage" target/held "$TOKENIZER" target/route-live target/windows --sha256 "$qhash"
python bench/paired_routes_report.py target/route-live target/route-memo "$labels" target/route-report
```

**Run section 17 now, before starting the slower answer comparison.** The window test splits the same shuffle into 128, 128, 128 and 76 questions. Each starts with a new copy of the live decision database and no cached questions. A second process repeats that window with the query vectors still present. Both processes use a fixed catalog. The report checks all response hashes, ranks, follow-ups, tokens, model encodes and decision sources. `request_s` sums timed calls. `with_launch_s` also counts subprocess launch. Neither includes catalog preparation or offline scoring. The unblocked memo run follows the live benchmark, so changes in CPU load can affect timings.

**여기서 바로 17절을 실행하고 이후에 16절을 진행합니다.** 질문 128개 이하로 나눈 창마다 별도의 캐시에서 시작합니다. 창을 처음 처리할 때와 새 프로세스로 같은 창을 다시 처리할 때를 비교합니다. 실제 질문이 서로 다르면 반복 검색의 절감 폭을 기대하기 어렵습니다. 재생 측정은 실시간 측정 뒤에 진행하므로 시스템 부하 차이를 완전히 제거하지는 못합니다.

## 16. Compare route answers · 라우팅 뒤의 정답 비교

First run the dry check below. Only add `--live` if you intend to pay for generation. Use section 5's isolated omp profile and identical system instructions. A prior run is optional. Add `--reuse-matching PATH` to **both** commands only for a verified earlier answer run with the same system prompt, flags, scoring rules and model. Matching keys cover model argument, full question record and ordered passage text. They cannot verify the prior system instructions. The benchmark reuses identical prompts to control generation variance. See section 7 for a different test with independent generations.

먼저 아래 명령으로 고유 요청 수를 확인합니다. 첫 번째 명령에 `--live`를 붙이면 비용이 발생합니다. 두 번째는 답변 생성이 완료된 뒤 실행합니다. 재사용할 때는 두 명령에 모두 `--reuse-matching PATH`를 추가합니다. 기존 시스템 지시와 채점 방법이 같음을 확인해야 합니다. 표의 시간과 토큰은 각 방식을 따로 쓸 때의 합계입니다. 실제 추가 호출은 `route-calls.csv`의 `new` 행에서 확인합니다. 라우팅 비용은 생성 토큰에 포함되지 않습니다.

```sh
model="${OMP_MODEL:?Use the same DeepSeek V4.1 Flash Eco profile and reasoning level}"
r=target/route-live
python bench/paired_answers.py target/held target/route-answers bm25="$r/bm25.csv" adaptive="$r/adaptive.csv" semantic="$r/semantic.csv" hybrid="$r/hybrid.csv" live="$r/live.csv" memo=target/route-memo/memo.csv --model "$model" --workers 1
# After the authorized live run finishes:
python bench/paired_routes_answers.py target/held "$r" target/route-memo target/route-answers target/route-report --model "$model" --rates 0.03 0.0006 0 0.12 --live-usd 0.011225214
python bench/paired_route_thresholds.py target/held "$r" target/route-memo target/route-answers target/route-report/route-thresholds.csv --model "$model"
```

The four rates are USD per million uncached input, cached input, cache write and output tokens in the published run. Replace them and the total charge for live decisions with your metered values. The threshold sweep replays recorded decisions against existing candidates. It cannot estimate a different prompt, and selecting a threshold on these cases would require a separate evaluation set.

위 요율과 실시간 판단 비용은 이 측정에 사용한 예시입니다. 실제 사용한 요율과 청구액을 넣습니다. 임계값 표는 저장한 결정과 답변으로 계산한 사후 진단입니다. 임계값을 고를 때는 별도 평가 자료를 남겨 두세요.

## 17. Reuse the graph and document vectors · 그래프와 문서 벡터 재사용

Use the section 15 windows immediately. The control disables graph and document vector reuse inside a stream. Both sides keep the same cached decisions, query vectors and immutable SQLite catalog. The test removes API keys and verifies that each result matches the recorded response. Each of the two batches alternates the order over four rounds and four windows. Use new paths for each batch.

15절을 마치면 바로 실행합니다. 고정 색인으로 한 스트림에서 그래프와 문서 벡터를 다시 쓰는 효과만 비교합니다. 두 조건 모두 판단과 질문 벡터가 이미 있고 API 키는 제거합니다. 최초 호출과 후속 호출, 최대 메모리를 구분하고 응답 바이트를 대조합니다.

```sh
for i in 1 2
do
  python bench/paired_graph.py "$prepage" "$exe" target/held target/windows "target/graph-$i" --rounds 4
done
python bench/paired_graph_report.py target/graph-report target/graph-1 target/graph-2
```

## 18. Overlap routing with query encoding · 검색 판단과 로컬 질의 인코딩

The default command runs an offline loopback smoke test. It checks the first cold lookup, one used speculative vector, a BM25 decision that discards a vector without writing it, a decision-cache hit and a query-vector hit. Use a local CPU Gemma catalog from section 15. Only `--live` contacts Jev. Each question then incurs **two** decision requests. Verify the public questions, endpoint and account before choosing live execution.

기본 명령은 로컬 모의 서버에만 연결합니다. 새 문항에 대한 두 방식의 실시간 판단을 비교하려면 첫 명령에 `--live`를 추가합니다. 460문항 전체에 920회 과금됩니다. 검색 조건마다 별도 프로세스와 빈 질문 캐시를 쓰고, 같은 문항 안에서 실행 순서를 번갈아 바꿉니다. 각 조건은 문서 벡터만 갖고 시작합니다.

```sh
base=target/route-live/seed/cache/search.sqlite3
qhash=$(sha256sum "$labels" | cut -d' ' -f1)
python bench/paired_overlap.py "$exe" target/held "$TOKENIZER" "$base" target/overlap --sha256 "$qhash"
# After the optional paid run, replay its serial classifications without an API key.
python bench/paired_overlap.py "$exe" target/held "$TOKENIZER" "$base" target/overlap-repeat --sha256 "$qhash" --replay target/overlap
# This verifies all decisions against the earlier fixed retrieval modes and answer keys.
python bench/paired_overlap_report.py target/held target/route-live target/route-memo target/route-answers target/overlap/paired.csv target/overlap-report --model "$model" --replay target/overlap-repeat/replay.csv --live-usd "${BOTH_ROUTES_USD:?Enter the measured combined routing cost}"
```

The comparison preserves different live decisions. It validates each result against the corresponding fixed search mode. The replay feeds exactly the serial route and depth choices with their original confidence values to the overlapping stream via loopback. This checks the response bytes without billing or simulating network latency. Keep raw logs local. Elapsed time per query includes follow-up reads. It excludes rate pacing. The route timer includes concurrent encoding when the two tasks overlap.

두 실시간 판단이 달라진 문항도 보존합니다. 재생 단계는 순차 실행 당시의 판단과 확률을 로컬에서 그대로 반환하고, 병렬 실행 결과를 순차 실행 결과와 대조합니다. 재생으로 속도를 추정하지 않습니다. 보고서에는 두 조건의 실시간 판단을 합친 실제 USD를 넣습니다. 답변의 완전 일치는 16절에서 검증한 동일 입력의 답변을 사용합니다. 새 답변은 생성하지 않습니다.
