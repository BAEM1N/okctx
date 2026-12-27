# 설치와 첫 검색

[English](Start.md)

## 설치 방식 선택

처음에는 임베딩과 원격 판단을 끄고 시작한다. 설치 명령은 사용자 설정을 저장한다. 이미 설치했다면 `okctx config`로 현재 설정부터 확인한다.

**Windows x64** — ZIP을 전부 풀고 `install.ps1`이 있는 폴더에서 PowerShell을 연다. 소스에서 시작할 때는 PowerShell 7, Rust stable, Visual Studio C++ 빌드 도구, CMake, curl을 준비하고 `./package.ps1`로 만든 `target/okctx-win-x64.zip`을 별도 폴더에 푼다.

```powershell
./install.ps1 -Yes -Embedding off -Decision off
$env:Path = "$HOME\.cargo\bin;$env:Path"
```

**macOS와 Linux** — Rust stable, CMake, C/C++ 빌드 도구를 준비한다. macOS는 Xcode Command Line Tools, Ubuntu는 build-essential과 pkg-config를 사용한다. 소스 루트에서 실행한다.

```sh
OKCTX_SKIP_RUNTIME=1 sh install.sh --yes --embedding off --decision off
export PATH="$HOME/.local/bin:$PATH"
```

위 PATH 설정은 현재 셸에만 적용된다. 나중에 임베딩이 필요하면 생략 옵션 없이 `sh install.sh`를 실행한다. Apple Silicon 및 Linux x86_64·arm64에서는 CPU 런타임을 내려받는다. Intel Mac에서 임베딩을 쓰려면 호환 런타임을 별도로 준비한다.

## 예제 번들 검증

소스 또는 압축을 푼 폴더의 루트에서 실행한다. 후보 ID는 `project:search.md`이고 2번 절은 ‘후보 선택’으로 시작한다.

```sh
okctx --version
okctx paths
okctx context "지식 검색" --scope project --mode bm25
okctx context project:search.md --section 2
```

## 기존 프로젝트로 옮기기

프로젝트 루트에 `okf/` 폴더를 만들고 [지식 추출](Capture-KO.md)에 따라 첫 문서를 만든다. 현재 위치부터 상위 폴더로 올라가며 각 단계에서 `okf/`, `.okf/`, `docs/okf/` 순으로 찾고 Git 또는 project.yaml 경계에서 멈춘다. 특정 폴더를 읽을 때는 `--project ./okf`로 경로를 지정한다. 개인 번들의 기본 위치는 `$HOME/.okf`다.
