# Install okctx with an agent

[한국어](#한국어) · [Install](INSTALL.md) · [설치](INSTALL.ko.md)

Start in the user's project. Offer **recommended settings** or **custom choices** before installing. Explain where the executable and settings will go. Never ask for API keys in chat.

1. With no binary, use the table below. With an available binary, run `okctx agent setup` and `okctx setup --plan`. For an extracted Windows package run `.\install.ps1 -Plan`. On macOS/Linux use `sh install.sh --plan` with a built binary. Preview does not install, download models or save settings.
2. Summarize current → proposed changes, estimated model download, remote access, cache costs and warnings. Keep saved choices unless asked to change them. Ask only about unresolved preferences. For a custom plan, repeat the preview with explicit flags.
3. Show the final choices and request approval. For an installed CLI use the approved `apply_argv` as an argument array, never as shell source. For a fresh install follow [Install](INSTALL.md), passing the same explicit flags with `--yes` or their PowerShell equivalents with `-Yes`. Source installation normally downloads the CPU runtime even with embeddings off.
4. Check `okctx config` and show `okctx agent hook`. Ask before editing existing project instructions.

| Choice | Starting point | When to change |
|---|---|---|
| Embedding | off | Local semantic search. Gemma ≈346 MB, Qwen ≈625 MB, both cost more CPU and storage. |
| Decision | off | Routing sends only the query to the configured gateway. Get approval before selecting Jev, Gemini, OpenAI or a custom alias. `--decision off` disables query routing only. `--mode remote` may send the query, titles and descriptions. Either `--evidence jev` or `--evidence gated` can send the query and up to 1,200 characters of the first passage. |
| Handoff | on if agent instructions detected | Resume previous work across sessions. |
| Review | off | Check changed sources, links and duplicates at close. |
| Grep index | off | Repeated literal searches on a large wiki. First scan and about 512 bytes per document plus SQLite overhead. Run `okctx watch` separately for live updates. |

## 한국어

사용자의 프로젝트에서 **추천값으로 진행**할지 **직접 선택**할지 먼저 묻습니다. 실행 파일과 설정 저장 위치를 안내합니다. 채팅으로 키를 요청하지 않습니다.

1. 실행 파일이 없으면 아래 기준으로 먼저 인터뷰합니다. 이미 있다면 `okctx agent setup --lang ko`와 `okctx setup --plan`을 실행합니다. Windows 압축 패키지는 `.\install.ps1 -Plan`, macOS/Linux는 빌드 후 `sh install.sh --plan`으로 설치·설정 저장·모델 다운로드 없이 확인할 수 있습니다.
2. 기존 설정은 유지합니다. 새 설치에서는 로컬 키워드 검색으로 시작하고 에이전트 지침이 감지되면 인수인계를 추천합니다. 의미 검색이 필요하면 Gemma 약 346MB 또는 Qwen 약 625MB를 제안합니다. 두 모델을 쓰면 연산량과 저장 공간이 늘어납니다. 검색 경로를 정할 때는 설정한 게이트웨이에 검색어만 보냅니다. 이 전송에 동의한 경우에만 Decision 제공자를 고릅니다. `--decision off`는 질의 라우팅만 끕니다. `--mode remote`는 검색어와 제목·설명을, `--evidence jev`와 `--evidence gated`는 검색어와 첫 본문 최대 1,200자를 전송할 수 있습니다. 종료 시 문서 점검과 반복 본문 검색용 필터는 선택 사항입니다. 필터는 최초 스캔과 문서당 약 512바이트에 SQLite 부가 공간이 듭니다. 실시간 변경 감지는 별도 터미널에서 `okctx watch`를 실행합니다.
3. 미정인 항목만 묻고 선택한 옵션으로 다시 미리 봅니다. 변경 전후, 다운로드 예상량, 외부 전송, 캐시 비용과 경고를 보여주고 승인을 받습니다. 설치된 CLI는 승인한 `apply_argv` 배열을 그대로 실행합니다. 문자열로 이어서 셸에 넘기지 않습니다. 첫 설치는 [설치 안내](INSTALL.ko.md)에 따라 아래 예시를 승인한 값으로 바꿔 실행합니다. 소스 설치는 기본적으로 CPU 런타임도 내려받습니다.
4. `okctx config`로 결과를 확인하고 `okctx agent hook`을 보여줍니다. 기존 프로젝트 지침 수정은 별도 동의를 받습니다.

### Example / 승인 후 실행 예시

Run the installer from the project using its full path if it lives elsewhere. For a keyword-only Unix installation, set `OKCTX_SKIP_RUNTIME=1` to skip the CPU runtime.

프로젝트 폴더에서 설치 스크립트의 실제 경로를 지정합니다. macOS/Linux에서 키워드 검색만 쓴다면 `OKCTX_SKIP_RUNTIME=1`로 CPU 런타임 설치도 생략할 수 있습니다.

```powershell
.\install.ps1 -Yes -Embedding off -Decision off -Handoff on -Review off -GrepIndex off
```

```sh
sh install.sh --yes --embedding off --decision off --handoff on --review off --grep-index off
```
