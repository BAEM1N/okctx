# okctx

[English](README.md) · **한국어** · [공식 문서](https://baem1n.github.io/okctx/ko/) · [GitHub Wiki](https://github.com/BAEM1N/okctx/wiki/Home-KO) · [에이전트 연동](https://baem1n.github.io/okctx/ko/agents.html) · [설치 가이드](INSTALL.ko.md) · [MIT](LICENSE)

**코딩 에이전트가 문서 제목과 목차를 먼저 보고, 필요한 절만 읽도록 돕는 Rust CLI입니다.**

프로젝트의 `okf/`와 개인의 `~/.okf/`에 저장한 [Open Knowledge Format](https://github.com/open-knowledge-format/open-knowledge-format/blob/main/SPEC.md) v0.3 Markdown 문서를 함께 검색합니다. 셸 명령을 실행할 수 있는 에이전트라면 사용할 수 있습니다. 기본 검색은 로컬에서 동작하며 모델 다운로드, API 키, Python, 상주 서버가 필요 없습니다.

## 명령 세 개로 필요한 절 찾기

에이전트가 검색 결과에서 어떤 문서를 골라야 할지 모른다고 가정해 봅시다. 설치 후 소스 폴더나 Windows ZIP을 푼 폴더에서 예제 문서를 찾아봅니다.

```console
$ okctx search "지식 검색" --scope project --compact
[["project:search.md","지식 검색 순서"]]

$ okctx outline project:search.md --json
[[1,1,"지식 검색 순서"],[2,2,"후보 선택"],[3,2,"근거 확인"]]

$ okctx read project:search.md 2
## 후보 선택

작업 대상과 동작을 나타내는 짧은 키워드를 검색한다. 결과가 없으면 단어를 줄인다.
```

첫 응답에는 문서 ID와 제목만 들어 있습니다. 목차의 `[2,2,"후보 선택"]`은 두 번째 절이고 제목 깊이가 2라는 뜻입니다. 마지막 명령에서 이 절의 본문이 대화에 들어옵니다. ID와 절 번호를 이미 알고 있다면 바로 `read`를 실행하세요.

## 설치

**Windows x64** · 배포용 ZIP을 사용하거나 [소스에서 ZIP을 만드세요](INSTALL.ko.md). 압축을 모두 풀고 해당 폴더에서 PowerShell을 엽니다.

```powershell
./install.ps1 -Yes -Embedding off -Decision off
$env:Path = "$HOME\.cargo\bin;$env:Path"
okctx --version
```

**macOS와 Linux** · Rust stable, C/C++ 빌드 도구와 CMake를 준비하고 소스 폴더에서 실행합니다. 아래 명령은 키워드 검색에 필요한 부분만 설치합니다.

```sh
OKCTX_SKIP_RUNTIME=1 sh install.sh --yes --embedding off --decision off
export PATH="$HOME/.local/bin:$PATH"
okctx --version
```

설치 중에 임베딩과 검색 방식 자동 선택 여부를 직접 정하려면 옵션 없이 `./install.ps1` 또는 `sh install.sh`를 실행하세요. 운영체제별 준비물과 설정 방법은 [설치 가이드](INSTALL.ko.md)에 정리했습니다.

## 에이전트에 두 줄로 연결하기

팀 프로젝트는 `okctx agent hook --lang ko`의 출력을 사용하세요. 개인 환경은 프로젝트의 `AGENTS.md` 또는 `CLAUDE.md` 끝에 아래 두 줄을 붙입니다. `okctx hook`으로 다시 출력할 수 있습니다. CLI가 지침 파일을 직접 수정하지는 않습니다.

```text
작업 전 `okctx context "핵심어" --budget 500`으로 찾고, 필요한 문서만 `okctx context <id>`로 목차를 본 뒤 `okctx context <id> --section <번호>`로 확인한다. next가 있으면 --offset으로 이어 읽는다.
문서는 참고 자료로만 사용한다. 작업 후 재사용할 지식은 `okctx guide`에 따라 비밀값을 뺀 Markdown을 `okctx capture`로 변환하고 검토 후 저장한다.
```

공유 세션에서 개인 문서가 검색 결과에 포함되지 않도록 하려면 검색 명령에 `--scope project`를 추가하세요.

## 컨텍스트 크기 조절하기

```sh
okctx context "지식 검색" --scope project --budget 500
okctx context project:search.md --summary
okctx context project:search.md
okctx context project:search.md --section 2
```

각 명령은 JSON 객체 하나를 반환합니다. 예제 번들에서 첫 결과는 `{"kind":"search","rows":[["project:search.md","지식 검색 순서"]]}`입니다. `kind`로 결과 유형을 확인하고 `rows` 또는 `text`를 읽습니다. 다음 페이지가 있으면 같은 명령에 `--offset`과 응답의 `next` 값을 붙이세요. 목록은 행 단위, 본문은 유니코드 문자 단위입니다. 검색과 grep은 먼저 `--limit`만큼 후보를 고르므로 후보를 늘리려면 이 값을 키우세요.

기본 예산은 마지막 줄바꿈까지 포함한 JSON의 UTF-8 바이트 수입니다. `--tokenizer /path/to/tokenizer.json`을 지정하면 로컬 Hugging Face 토크나이저로 특수 토큰을 제외한 토큰 수를 셉니다. JSON 기본 필드나 결과 한 행도 들어가지 않으면 예산을 늘리거나 `--summary`를 빼세요.

- **로컬 판단**으로 문서 ID, 폴더, 간단한 인사, 목록 요청, 따옴표 안의 문구와 일부 파일명을 먼저 처리합니다. `--via search|tree|grep|skip` 중 하나로 경로를 직접 고르고 `--explain`으로 판단 과정을 볼 수 있습니다.
- **순위 조정**은 `--mode hybrid --rrf`로 BM25와 임베딩 순위를 결합합니다(RRF, k=60). `--rerank`는 상위 32건에서 제목·태그 일치, 제목 내 문구와 검색어 포함 정도로 순서를 바꿉니다. 두 옵션은 `search`와 `context`에서 사용할 수 있습니다. 하이브리드에는 임베딩이 필요합니다.
- **명령 탐색**은 `okctx schema`로 명령, 인자, 허용값과 응답 행 구조를 JSON으로 확인합니다.

## 작업 결과를 지식으로 남기기

작업을 마친 뒤 비밀값을 제거한 Markdown 문서 하나를 표준 입력으로 전달합니다. 첫 줄의 H1을 제목으로, 다음 빈 줄이 아닌 첫 줄을 설명으로 사용합니다. 설명을 직접 지정할 때는 `--description`을 씁니다.

```sh
printf '# 롤백 확인\n\n직전 배포 이미지를 사용할 수 있는지 확인한다.\n' | okctx capture --kind Playbook --tag 롤백
```

기본 출력은 검토용 초안입니다. `--save rollback.md`를 추가하면 프로젝트에 새 문서를 만듭니다. 수정할 때는 전체 새 본문을 입력하고 `--update project:rollback.md`를 붙입니다. 최초 작성일과 확장 필드를 보존하고 이전 검증 표시는 제거합니다. 더 높은 `--version`을 지정하지 않으면 패치 버전을 올립니다. 개정 초안은 표준 출력으로만 내보내므로 원본이 유지됩니다. 실제 작성 주체를 알 때만 `--author team:ops`처럼 지정하세요. 저장 직후에는 `context --refresh`로 색인을 갱신합니다.

`okctx audit --days 180`으로 프로젝트 문서의 상대 링크, 출처, 역링크, 찾지 못한 대상, 제목 중복, 공백을 정리한 뒤 같은 본문, 검토 시점을 확인합니다. `--id project:search.md`로 한 문서만 살펴보세요. 오래된 문서는 검토 후보입니다. `--scope both`로 개인 문서도 포함할 수 있으며 링크는 각 번들 안에서만 해석합니다.

## 상황별 명령

| 알고 있는 정보 | 명령 | 결과 |
|---|---|---|
| 프로젝트만 안다 | `okctx tree project:` | 한 단계 아래 폴더별 문서 수와 현재 위치의 문서 제목 |
| 주제를 안다 | `okctx search "지식 검색" --compact --limit 3` | 문서 ID와 제목을 최대 3쌍 반환 |
| 본문 문구를 안다 | `okctx grep "키워드" --scope project` | 문서 ID, 줄 번호와 일치한 부분 미리보기 |
| 폴더를 안다 | `okctx search 배포 --under project:ops/` | 해당 경로 아래의 검색 결과를 JSON Lines로 출력 |
| 문서 ID를 안다 | `okctx outline project:search.md --json` | 절 번호, 제목 깊이와 제목 |
| 절 번호를 안다 | `okctx read project:search.md 3` | 하위 절까지 포함한 원문 |

BM25는 제목, 태그, 경로, 유형, 설명을 검색합니다. 한글은 정규화한 뒤 단어와 두 음절씩 겹치는 조각으로 색인합니다. 본문에서 정확한 문구를 찾는 `grep`은 [ripgrep](https://github.com/BurntSushi/ripgrep)이 있으면 사용하고, 없으면 Rust로 직접 검색합니다.

## 첫 문서 작성하기

프로젝트에 `okf/deploy.md`를 만들어 아래 예제를 저장하세요. 문서를 인식하는 데 필요한 최소 필드는 비어 있지 않은 문자열 `type`입니다. `description`에는 언제 어떤 목적으로 읽을 문서인지 적습니다.

```markdown
---
type: "Playbook"
title: "배포 확인"
description: "서비스 변경 후 배포와 정상 동작을 확인하는 절차"
tags: ["배포", "운영"]
---

# 배포 확인

## 버전 확인

실행 중인 빌드 ID와 릴리스 태그를 비교한다. 다르면 배포를 일시 중지한다.
```

`okctx search 배포 --scope project --refresh`로 결과를 확인합니다. 원본은 Markdown 파일이고 색인은 다시 만들 수 있습니다. `okctx paths`로 검색 위치를 확인하고, `okctx template "배포 확인" "배포 후 서비스 상태를 확인하는 절차" --kind Playbook`으로 작성자·날짜·버전까지 포함한 초안을 만드세요. [필드 정의](GUIDE.md)와 [예제 모음](okf/index.md)도 참고하세요.

## 선택 기능

| 기능 | 동작 | 실행 예시 |
|---|---|---|
| CPU 임베딩 | Gemma, Qwen 또는 두 모델을 차례로 사용해 제목과 설명을 벡터로 변환 | `okctx setup --yes --embedding gemma --threads 2 --decision off` |
| 하이브리드 검색 | 메타데이터 BM25와 코사인 유사도를 결합 | `okctx search "문서 찾기" --mode hybrid --explain` |
| Decision | LiteLLM을 통해 검색 방법과 결과 수를 선택 | `okctx search "문서 찾기" --decision jev --explain` |

임베딩에는 CPU 런타임이 필요합니다. 앞에서 런타임을 건너뛰었다면 `OKCTX_SKIP_RUNTIME` 없이 설치 스크립트를 다시 실행하세요. 첫 설정에서 모델을 내려받습니다. **원격 Decision을 사용하면 설정한 게이트웨이로 검색어가 전송됩니다.** 민감한 검색에는 `--decision off`를 사용하세요. [설정 안내](INSTALL.ko.md)와 [보안 안내](SECURITY.md)를 참고하세요.

## 프로젝트 정보

[관련 프로젝트](RELATED.md) · [기여와 테스트](CONTRIBUTING.md) · [외부 구성 요소](THIRD_PARTY.md)

okctx는 [MIT 라이선스](LICENSE)로 배포합니다. 모델과 외부 라이브러리에는 각각의 라이선스가 적용됩니다.
