# Install and verify okctx

[한국어](Start-KO.md)

## Choose your install

For a local first run, disable embeddings and remote decisions. This saves user settings. If already configured, skip installation and inspect `okctx config`.

**Windows x64** — Extract the entire ZIP. In PowerShell, run these commands beside `install.ps1`. To build the ZIP from source, run `./package.ps1` with PowerShell 7, stable Rust, Visual Studio C++ Build Tools, CMake and curl, then extract `target/okctx-win-x64.zip` separately.

```powershell
./install.ps1 -Yes -Embedding off -Decision off
$env:Path = "$HOME\.cargo\bin;$env:Path"
```

**macOS and Linux** — Start in the source directory with stable Rust, CMake and a C/C++ toolchain. On macOS use Xcode Command Line Tools. On Ubuntu install build-essential and pkg-config.

```sh
OKCTX_SKIP_RUNTIME=1 sh install.sh --yes --embedding off --decision off
export PATH="$HOME/.local/bin:$PATH"
```

The PATH changes last for this shell. To add embeddings later, rerun `sh install.sh` without the skip variable. The installer downloads a CPU runtime on Apple Silicon and Linux x86_64 or arm64. Intel Macs need a compatible runtime for embeddings.

## Verify the supplied bundle

From the checkout or extracted ZIP root, run the commands below. The first hit has ID `project:release.md`. Section 2 starts with “Check the version”.

```sh
okctx --version
okctx paths
okctx context deploy --scope project --mode bm25
okctx context project:release.md --section 2
```

## Move into your project

Create `okf/` in the project and add a concept using [Capture](Capture.md). Discovery walks upward, checking `okf/`, `.okf/` and `docs/okf/` at each level until a Git or project.yaml boundary. Use `--project ./okf` to target one folder explicitly. The separate personal bundle defaults to `$HOME/.okf`.
