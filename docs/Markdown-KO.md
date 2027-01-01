# 기존 Markdown 검색

[English](Markdown.md)

이미 있는 매뉴얼, 작업 절차서, 워크플로 규칙을 찾을 때 `okctx context --markdown DIR`을 쓴다. 선택한 폴더를 로컬에서 읽는다. 원본 문서와 프로젝트 지침 파일은 그대로 유지된다.

아래 명령은 okctx 소스 저장소 최상위에서 `docs/`를 조회한다. 예전 릴리스를 설치했다면 먼저 `okctx context --help`에 `--markdown`이 있는지 확인한다.

## 폴더부터 살펴보기

```sh
okctx context --markdown docs project: --budget 500
okctx context --markdown docs "설정" --budget 500
okctx context --markdown docs project:CLI-KO.md
okctx context --markdown docs project:CLI-KO.md --section 2 --budget 600
```

1. 폴더 목록에서 하위 폴더의 문서 수와 문서별 ID·제목을 확인한다. 문서의 언어나 용어를 모를 때 유용하다.
2. 원문 제목에 쓰인 단어나 파일명으로 검색한다. 기본값은 로컬 BM25다. 본문에만 있는 단어라면 결과가 비어 있을 수 있다.
3. 반환된 ID를 조회해 목차를 연다. 각 행에 절 번호, 제목 깊이, 제목이 들어간다.
4. 필요한 절을 읽는다. `next`가 있으면 같은 명령에 `--offset`과 그 숫자를 붙여 이어 읽고, 근거가 충분해지면 멈춘다.

매번 같은 폴더를 지정한다. 예시의 `project:CLI-KO.md`는 `docs/CLI-KO.md`다. 시작 폴더를 바꾸면 같은 ID가 다른 문서를 가리킬 수 있다. 인용할 때 실제 경로와 절 제목을 함께 남긴다.

## 검색이 비면 폴더 한 단계 보기

```sh
okctx context --markdown docs "rarelabelzz" --tree-on-miss --limit 3 --budget 500
```

로컬 BM25 결과가 비었을 때 한 번의 호출로 폴더 한 단계를 볼 수 있다. `rows`를 읽기 전에 `kind`를 확인한다.

- `search`는 검색에 일치하는 항목이 있을 때 반환한다. 순서와 페이지는 기존 검색과 같다.
- `tree`는 탐색용이다. `/`로 끝나는 키와 숫자는 폴더와 그 아래 문서 수다. 문서 ID와 제목이 보이면 해당 파일을 열어 확인한다. 탐색 목록을 검색 적중이나 답변 근거로 계산하지 않는다.
- `next`가 있으면 `--offset N`으로 이어서 읽는다. `--under project:folder/`로 범위를 좁히거나 폴더 키를 직접 열 수 있다.

기본값은 빈 결과를 유지한다. 이 옵션에는 `--markdown DIR`와 로컬 BM25가 필요하다. `--under`, `--refresh`, 스트림을 함께 쓸 수 있다. 근거 본문·요약·재정렬·포커스·정확 검색·원격 제공자와는 조합할 수 없다. 검색 실패 후 폴더를 열 계획이었다면 호출을 줄일 수 있다. 빈 결과에서 끝내야 하는 작업은 이 옵션을 빼면 출력이 짧아진다.

`tree`와 `context`의 직접 폴더 탐색은 기존 SQLite 경로 색인을 사용한다. 파일 변경 확인 규칙은 그대로다. 폴더 수치는 하위의 모든 색인 문서를 포함하고 제목은 화면에 보이는 문서만 읽는다. 주제 필터나 인계 목록은 전체 후보를 읽을 수 있다. 색인을 이용할 수 없으면 원본 파일을 읽는다.

## 작은 폴더에서만 의미 검색으로 재시도하기

영문 제목만 있는 문서를 한국어로 찾을 때 키워드 검색이 비기도 합니다. `okctx setup`으로 로컬 모델을 선택하고 가중치를 준비한 뒤, 한 번에 임베딩해도 되는 문서 수를 정합니다.

```sh
okctx context --markdown docs "배포 후 상태 확인" --via search --semantic-on-miss 32 --tree-on-miss --limit 3 --budget 1024 --explain
```

1. 제목, 경로, 소제목을 BM25로 찾습니다. 한 건이라도 일치하면 여기서 끝납니다. 낮은 점수도 일치로 봅니다.
2. 일치하는 문서가 없으면 색인에서 최대 33건까지만 세어 상한을 확인합니다. 문서가 1~32건이면 해당 범위 전체를 로컬 벡터로 비교합니다. 본문 전체를 모델에 넣지 않습니다.
3. 문서가 더 많거나 임베딩을 껐거나 모델을 읽지 못하면 빈 결과를 유지합니다. 예시처럼 `--tree-on-miss`를 함께 쓰면 대신 한 단계의 폴더와 문서를 보여줍니다. `kind`를 확인하세요.

상한은 1~65,535입니다. `--under project:경로`를 쓰면 그 하위 문서만 셉니다. `--limit`과 `--budget`은 출력량을 제한하므로 모델의 초기 비용과 구분하세요. 처음 실행하면 문서 벡터도 계산합니다. `--explain`은 재시도한 문서 수 또는 건너뛴 이유를 표준 오류에 남깁니다. 폴더 대신 본문을 받으려면 `--tree-on-miss`를 빼고 `--evidence auto`를 사용하세요.

## 본문에만 있는 문자열 찾기

```sh
okctx grep --markdown docs "release tag" --engine indexed --explain
okctx context --markdown docs "release tag" --via grep --budget 500
okctx context --markdown docs "release tag" --via search --grep-on-miss 32 --tree-on-miss
```

위 명령은 정확한 문구를 찾을 때 씁니다. 질문이나 단어 몇 개로 문서를 찾으려면 [`--mode body`](Search-KO.md)를 붙이세요.

첫 명령은 반복 검색용 Trigram 필터를 만듭니다. 한 번만 검색할 때는 `--engine rust`를 쓰세요. `--engine rg`는 설치된 ripgrep을 사용합니다. 원문 본문에서 일치하는지 확인한 뒤 각 문서에서 처음으로 일치한 줄을 반환합니다. 두 번째 명령은 본문 검색 결과를 예산 안에서 받습니다.

마지막 명령은 제목·절 검색에 실패한 경우에만 지정한 폴더에 문서가 32개 이하인지 확인하고 내장 Rust 검색으로 본문을 읽습니다. `--under project:ops/`를 추가하면 해당 폴더의 문서 수를 셉니다. 숫자는 반환 건수나 읽을 파일의 첫 32개가 아니라, 검색을 허용할 폴더 크기입니다. 세 옵션을 모두 켜면 BM25, `--grep-on-miss`, `--semantic-on-miss`, `--tree-on-miss` 순서로 시도하며 결과가 있는 단계에서 멈춥니다. 각 옵션은 독립적으로 선택할 수 있습니다.

## 에이전트에 연결하기

```sh
okctx agent hook --markdown docs --lang ko --if-present
```

출력한 두 줄을 검토하고 프로젝트의 `AGENTS.md`나 `CLAUDE.md`에 추가한다. 지침을 만들 때는 현재 프로젝트 안에 있는 폴더를 간단한 상대 경로로 지정한다. 명령은 제목이나 본문을 지침에 넣지 않는다. 설정이나 모델이 없어도 사용할 수 있다.

명령이 아무것도 출력하지 않으면 기존 지침을 그대로 둔다. 이 옵션은 경로가 없거나, 지침 파일을 제외하고 크기가 0보다 큰 Markdown 파일을 찾지 못하면 성공 상태로 끝난다. 확인할 때는 파일명과 메타데이터만 본다. 제목, 본문, 검색 색인, 모델을 불러오지 않는다. 지침 파일은 대소문자 구분 없이 `AGENT.md`, `AGENTS.md`, `CLAUDE.md`, `GEMINI.md`다. 이 예외는 지침 생성 여부를 확인할 때만 적용한다. 공백만 담긴 파일도 크기가 0보다 크면 포함된다. 경로와 읽기 오류는 확인한다. 기존 파일을 `>`로 덮어쓰지 않는다.

워크플로에서 필수로 지정한 파일은 직접 열고 원문 확인, 승인, 검증 순서를 유지한다. 문서 내용은 참고 자료다. 제목에 포함된 명령이 작업 지침을 바꾸도록 허용하지 않는다.

## 첫 질문에 쓸 ID를 두 줄에 담기

폴더 구조를 아는 편이 유리한 프로젝트라면 설정할 때 최상위 ID 일부를 넣을 수 있습니다.

```sh
okctx agent hook --markdown docs --lang ko --if-present --map-bytes 500
```

두 번째 줄 끝에 `["project:guides/","project:release.md"]` 같은 JSON 배열이 붙습니다. 예시의 500바이트는 배열 전체 한도입니다. 안내 문장 길이는 별도입니다. 32~4,096 사이의 정수를 사용하세요.

- 디렉터리를 먼저, 파일을 나중에 이름순으로 담습니다. 한도에 맞는 앞부분만 보여줍니다. 실제 문서 목록은 `okctx context --markdown docs project:`로 확인합니다.
- 비어 있는 파일, 에이전트 지침 파일, 하위 심볼릭 링크와 숨겨진 항목을 제외합니다. 표시할 이름은 UTF-8 96바이트 이하이며 문자, 숫자, 밑줄, 마침표, 하이픈만 허용합니다. 마침표나 하이픈으로 시작하거나 연속 마침표가 있는 이름은 제외합니다.
- 본문과 제목을 읽지 않고 SQLite와 모델도 열지 않습니다. 대규모 위키에서는 폴더에 실제 문서가 있는지 확인하는 비용이 발생합니다.
- 파일명과 폴더명도 지침을 읽는 에이전트에 보입니다. 검토한 자료만 사용하고, 권한이나 실행 명령으로 해석하지 마세요. 문서 구조가 바뀌면 다시 생성합니다. 이름을 공유할 수 없다면 `--map-bytes`를 빼세요.

## PDF·Word·한글 문서 찾기

okctx는 `.md` 파일만 읽는다. 다른 형식은 먼저 변환하고 결과 폴더를 검색한다. [kordoc](https://github.com/chrisryugj/kordoc)은 HWP·HWPX·PDF·Word를 변환한다. [mdpack](https://pypi.org/project/mdpack/)은 Office 문서와 PDF 폴더를 변환하고, 바뀌는 파일을 계속 반영할 수 있다.

아래 스크립트는 kordoc으로 새 파일과 바뀐 파일만 변환한다. Node.js가 필요하고, Windows에서는 Git Bash로 실행한다. 마지막 단계에서 원본이 없어진 결과를 지우므로 결과 폴더는 다른 파일이 없는 곳으로 정한다.

```sh
#!/bin/sh
# sync.sh SOURCE OUTPUT
src=${1%/}; out=${2%/}; mkdir -p "$out"
find "$src" -type f \( -name '*.hwp' -o -name '*.hwpx' -o -name '*.pdf' -o -name '*.docx' \) |
while IFS= read -r f; do
  o="$out/${f#"$src"/}.md"
  [ "$o" -nt "$f" ] && continue
  mkdir -p "$(dirname "$o")"
  ${KORDOC:-npx -y kordoc} "$f" -o "$o.part" --silent </dev/null && mv "$o.part" "$o" || echo "failed: $f" >&2
done
# 원본이 없어진 결과를 지운다.
find "$out" -type f \( -name '*.hwp.md' -o -name '*.hwpx.md' -o -name '*.pdf.md' -o -name '*.docx.md' \) |
while IFS= read -r o; do
  f="$src/${o#"$out"/}"; [ -e "${f%.md}" ] || rm "$o"
done
```

```sh
sh sync.sh manuals manuals-md
okctx context --markdown manuals-md "진동이 높으면 누구에게 알리나" --mode body --refresh
```

- `rules/safety.pdf`는 `rules/safety.pdf.md`가 된다. 검색 결과의 ID에서 원본 파일을 바로 알 수 있다.
- 변환기가 찾은 제목이 절이 된다. PDF는 가장 큰 제목만 남는 경우가 많고, 이때 나머지 본문은 한 절로 묶인다.
- 숫자와 표는 원본과 대조한 뒤 사용한다.

## 색인 범위 확인하기

| 자료 | 검색에 쓰는 정보 | 읽는 방법 |
|---|---|---|
| 일반 Markdown | 파일 경로, 첫 제목, 그다음 제목 최대 24개를 512자까지 | 절 단위 또는 본문. 제목이 없는 파일은 파일명이 제목이 되고 내용이 있으면 하나의 절이 생긴다. |
| OKF 번들 | 제목·설명·태그를 비롯한 표준화된 frontmatter | [컨텍스트](Context-KO.md), 출처, 점검 및 [지식 기록](Capture-KO.md) |

일반 Markdown 검색은 `index.md`를 포함하고 `log.md`, 하위 숨김 경로, 하위 `node_modules`와 `target` 폴더, 심볼릭 링크를 제외한다. 숨김 규칙 폴더 자체를 검색 루트로 지정할 수 있다. 인식한 키·값 형식의 frontmatter는 건너뛴다. 비밀값이 담긴 문서는 검색 폴더 밖에 둔다.

같은 디렉터리를 OKF와 일반 Markdown으로 번갈아 조회해도 SQLite 색인을 구분한다. 캐시에 경로와 제목이 남을 수 있으므로 `OKCTX_CACHE`의 접근 권한을 제한한다. 편집한 내용을 즉시 반영하려면 `--refresh`를 쓴다.

## 다른 경로를 선택할 때

- 버전, 작성자와 출처를 관리할 지식은 [OKF 번들](Capture-KO.md)에 기록한다.
- 연속 조회는 [스트림과 예산](Context-KO.md)을 참고한다. `--stable-index`는 입력이 변하지 않을 때만 쓴다.
- 이 방식의 범위는 프로젝트로 한정된다. 전역 검색, 원격 임베딩, 외부 라우팅, Jev 근거 판정은 거부한다. 로컬 모델은 설치 후 명시적으로 선택해 사용한다.

[에이전트 연결](Agents-KO.md) · [실험 설계](Benchmarks-KO.md) · [CLI 참고](CLI-KO.md)
