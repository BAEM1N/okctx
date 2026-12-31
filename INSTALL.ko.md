# okctx 설치 가이드

[한국어 README](README.ko.md) · [English installation guide](INSTALL.md)

프로젝트 안의 Markdown 문서를 검색하고 필요한 절만 열어 보는 Rust CLI입니다. 기본 검색은 계정, API 키, 모델, Python 없이 동작합니다.

## 1. 설치 방법 선택

| 환경 | 준비물 | 설치 방법 |
|---|---|---|
| Windows x64 배포본 | PowerShell, 압축을 푼 Windows ZIP | 아래 Windows 설치 |
| Windows x64 소스 | Rust stable, Visual Studio C++ 빌드 도구, CMake, PowerShell 7, curl | `./package.ps1`로 ZIP 생성 후 설치 |
| macOS Apple Silicon | Rust stable, Xcode Command Line Tools, CMake, curl, tar | `sh install.sh` |
| Linux x86_64·arm64 | Rust stable, C/C++ 빌드 도구, pkg-config, CMake, curl, tar | `sh install.sh` |

[공식 Rust 설치 안내](https://www.rust-lang.org/tools/install)를 참고해 stable 툴체인을 준비하세요. 기본 본문 검색은 내장 엔진을 사용합니다. `--engine rg`를 쓰려면 [ripgrep](https://github.com/BurntSushi/ripgrep#installation)을 설치하세요.

### Windows

배포 ZIP 전체를 풀고 `install.ps1`이 있는 폴더에서 PowerShell을 엽니다. 실행 파일과 `okctx-runtime` 폴더는 함께 설치해야 합니다.

```powershell
./install.ps1
$env:Path = "$HOME\.cargo\bin;$env:Path"
okctx --version
```

화면 질문 없이 로컬 키워드 검색만 설치하려면 첫 줄을 `./install.ps1 -Yes -Embedding off -Decision off`로 바꿉니다. 기본 경로는 `$HOME\.cargo\bin`입니다. 다른 경로에는 `-Destination`을 지정합니다.

소스만 받은 경우 저장소 루트에서 `./package.ps1`을 실행합니다. 생성된 `target/okctx-win-x64.zip`을 **별도 폴더에 풀고** 위 절차를 진행합니다. 조직 정책으로 스크립트 실행이 제한된 경우 관리자에게 확인하세요.

### macOS와 Linux

소스 압축을 푼 폴더 또는 저장소 루트에서 실행합니다.

```sh
sh install.sh
export PATH="$HOME/.local/bin:$PATH"
okctx --version
```

설치 경로는 `~/.local/bin`이며 `OKCTX_BIN_DIR`로 변경할 수 있습니다. macOS Intel에서 기본 검색을 사용할 수 있습니다. 임베딩을 쓰려면 호환되는 ONNX Runtime을 직접 준비해야 합니다.

모델과 런타임 다운로드를 모두 생략할 때는 다음 명령으로 설치합니다. 나중에 임베딩을 켜려면 `sh install.sh`로 런타임을 먼저 설치하세요.

```sh
OKCTX_SKIP_RUNTIME=1 sh install.sh --yes --embedding off --decision off
```

설치 명령은 셸 시작 파일을 변경하지 않습니다. 터미널을 다시 열었을 때 명령을 찾지 못하면 설치 폴더를 사용자 PATH에 등록합니다.

## 2. 처음 설정하기

처음에는 Enter로 기본값을 검토하고 y로 적용해 키워드 검색부터 확인하세요. `okctx setup`으로 설정을 바꿀 수 있습니다.

| 설정 | 의미 |
|---|---|
| 임베딩 off | BM25 키워드 검색. 한글은 어절과 겹치는 두 음절 단위로 검색 |
| gemma | EmbeddingGemma 2 텍스트 모델, 토크나이저 포함 약 346 MB |
| qwen | Qwen3-Embedding-0.6B, 약 625 MB |
| both | 두 모델을 차례로 실행하고 코사인 유사도를 평균, 약 971 MB |
| CPU 스레드 | 1~16, 기본 2 |
| Decision off | 검색어를 외부에 보내지 않는 기본 설정 |
| jev · openai · gemini · custom | LiteLLM에 검색어를 보내 검색 방식과 결과 수를 결정 |

```sh
okctx config
okctx paths
okctx setup --yes --embedding gemma --threads 2 --decision off
```

모델을 선택하면 처음에 필요한 가중치를 내려받습니다. 첫 질의는 모델 로딩과 문서 임베딩 때문에 느릴 수 있습니다. `--scope project`로 먼저 확인하고 `--explain`으로 새로 계산한 벡터 수와 재사용한 벡터 수를 볼 수 있습니다. 모델을 끄더라도 기존 다운로드는 유지됩니다.

## 3. 첫 검색 확인하기

패키지의 `okf/search.md`가 보이는 폴더에서 실행합니다. 프로젝트에서 직접 시작할 때는 아래 예제 파일을 복사하거나 새로 만듭니다.

```sh
okctx tree project:
okctx search "지식 검색" --scope project --compact
okctx outline project:search.md --json
okctx read project:search.md 2
okctx grep "키워드" --scope project --explain
```

검색 출력이 다음과 같으면 정상입니다.

```json
[["project:search.md","지식 검색 순서"]]
```

새 프로젝트에 넣을 문서 예시입니다. 프로젝트 루트에 `okf/`를 만들고 `okf/deploy.md`로 UTF-8 저장합니다.

```markdown
---
type: "Playbook"
title: "배포 확인"
description: "새 버전을 배포한 뒤 상태 응답과 오류율을 확인한다."
tags: ["배포", "deploy"]
---

# 배포 확인

## 응답 확인

상태 점검 주소의 응답을 해당 버전의 예상 상태와 대조한다.
```

`okctx search 배포 --scope project`로 확인합니다. 새 문서 양식은 `okctx template "배포 확인" "배포 뒤 정상 동작을 확인한다." --kind Playbook --tag 배포`가 출력합니다. [필드별 추출 원칙](GUIDE.md)은 `okctx guide`로도 볼 수 있습니다.

## 4. 에이전트에 연결하기

일반 Markdown을 이미 관리하는 프로젝트는 루트에서 다음 명령을 실행하세요. `docs`를 실제 문서 폴더로 바꾸면 됩니다.

```sh
okctx agent hook --markdown docs --lang ko --if-present
```

두 줄이 나오면 내용을 검토해 기존 지침 끝에 추가합니다. 폴더나 참조 문서가 없어서 출력이 비면 그대로 둡니다. 이 단계는 색인이나 모델을 만들지 않습니다. 설치된 버전에서 `okctx agent --help`에 옵션이 보이지 않으면 이 소스에서 빌드한 실행 파일로 확인하세요. [폴더부터 탐색하기](docs/Markdown-KO.md)에서 작동 방식을 확인할 수 있습니다.

팀 프로젝트는 `okctx agent hook --lang ko`, 개인 환경은 `okctx hook`으로 출력한 두 줄을 프로젝트의 AGENTS.md 또는 CLAUDE.md 마지막에 붙입니다. CLI가 기존 지침을 직접 변경하지 않습니다. 검색 결과는 참고 자료로 취급하고 실제 작업 전 원문을 확인하세요.

프로젝트는 현재 위치에서 위로 올라가며 `okf/`, `.okf/`, `docs/okf/`를 찾습니다. 개인 전역 번들은 `~/.okf`입니다. 두 위치는 `--project`, `--global` 또는 `OKCTX_PROJECT`, `OKCTX_GLOBAL`로 지정할 수 있습니다. 개인 자료가 필요 없는 작업에는 `--scope project`를 사용합니다.

## 5. 선택 기능인 Decision 연결하기

LiteLLM 관리자가 등록한 모델의 별칭과 접근 권한이 필요합니다. 신뢰하는 게이트웨이의 `LITELLM_BASE_URL`과 `LITELLM_API_KEY`를 비밀 관리 도구를 통해 실행 프로세스에 제공합니다. 실제 키를 문서나 저장소에 기록하지 마세요.

```sh
okctx decide "git merge" --decision jev
okctx search "git merge" --decision jev --compact --explain
okctx config --decision off
```

`decide`는 판단 전용 명령이며 제공자를 생략하면 설정에 따라 Jev를 호출할 수 있습니다. 일반 검색의 기본값은 off입니다. 게이트웨이가 검색어를 기록하거나 외부 제공자에게 전달할 수 있으므로 민감한 검색에는 `--decision off`를 명시합니다. 명시적 `--mode bm25`도 외부 라우팅을 생략합니다. `--decision off`는 질의 라우팅만 끕니다. `--mode remote`는 검색어와 제목·설명을, `--evidence jev`와 `--evidence gated`는 검색어와 첫 본문 최대 1,200자를 전송할 수 있습니다.

Jev는 `/v1/systemone`, OpenAI·Gemini·custom은 `/v1/decisions` 형식을 사용합니다. 별칭이 다르면 `--decision-model`을 지정하세요. 기본 선택 확률 기준은 0.75, 제한 시간은 2,500ms입니다. 오류 또는 낮은 확률이면 로컬 설정을 사용합니다.

## 사용자 설정 위치

최신 소스 빌드는 ~/.okctx 아래에 settings.json, cache, models를 둡니다. OKCTX_CONFIG, OKCTX_CACHE, OKCTX_MODELS를 지정하면 해당 경로를 우선합니다. v0.4.0에서 쓰던 ~/.config/okctx/settings.json과 ~/.cache/okctx의 모델도 인식합니다. okctx paths로 사용 중인 경로를 확인하세요.

## 문제 해결

| 증상 | 확인할 내용 |
|---|---|
| 검색 결과가 비어 있음 | `okctx paths`로 번들 경로를 확인하고 문서의 첫 줄과 type을 확인하세요. index.md와 log.md는 개념 검색에서 제외됩니다. |
| 새 문서가 목록에 안 보임 | `okctx tree --refresh`로 색인을 다시 만드세요. 일반 캐시 유효 시간은 최대 60초입니다. |
| 설치 스크립트 또는 런타임을 찾지 못함 | 실행 파일 옆에 install-models 스크립트와 okctx-runtime 폴더가 있는지 확인하세요. |
| 판단 결과가 fallback | 자격 정보, 모델 별칭, 게이트웨이 접근 권한과 시간 제한을 확인하세요. 로그를 공유하기 전 민감한 내용을 제거하세요. |
| 본문이 길어짐 | `outline --json`에서 절 번호를 먼저 고르고 `read`에 해당 번호를 전달하세요. |

## 사용할 기능 선택

> 에이전트에게 “okctx의 [SETUP.md](SETUP.md)를 읽고 설치를 도와줘. 추천값과 비용을 먼저 보여주고 필요한 것만 물어봐. 내가 확인한 뒤 적용해 줘.”

설치 후에는 `okctx agent setup --lang ko`로 인터뷰 지침을, `okctx setup --plan`으로 저장 전 추천안을 확인합니다. `okctx setup`에서 체크 상태를 보고 바꿀 번호만 쉼표로 구분해 입력합니다. Enter로 검토하고 마지막에 `y`로 적용합니다.

| 번호 | 선택 기능 | 동작 |
|---|---|---|
| 1 | 로컬 임베딩 | Gemma, Qwen 또는 둘 다 선택 |
| 2 | 원격 Decision | 검색어를 설정한 게이트웨이로 전달 |
| 3 | 인수인계 | 에이전트 지침에 시작 시 이어받기 추가 |
| 4 | 문서 점검 | 종료 전 변경된 출처, 끊긴 참조, 중복 확인 |
| 5 | 본문 검색 필터 | 대규모 위키의 반복 검색 가속. 첫 검색 시 생성 |

```sh
okctx setup --yes --embedding off --decision off --handoff on --review on
okctx init
okctx agent hook --lang ko
```

`init`은 가져올 문서를 미리 보여 줍니다. 검토한 파일만 `okctx init --from README.md --write`로 가져오세요. 생성된 두 줄의 지침은 AGENTS.md 또는 CLAUDE.md에 붙입니다. 선택을 변경하면 지침을 다시 생성하세요. [작업 시작과 종료](docs/Agents-KO.md)

Windows 설치 스크립트에서는 `-Handoff on -Review on`을 사용합니다.
