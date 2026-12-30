# Windows x64. Extract the CPU runtime and notices only. No Python installation required.
$ErrorActionPreference = 'Stop'
Push-Location $PSScriptRoot
try {
    cargo build --release --locked
    if ($LASTEXITCODE -ne 0) { throw "Rust build failed" }
    $runtime = "target/release/okctx-runtime"
    $dll = "$runtime/onnxruntime.dll"
    $expected = '443C0065FCDBA17618DDEF05050308F4B471893C5C7DA0337D6957C9073AD8A7'
    if (!(Test-Path -LiteralPath $dll) -or (Get-FileHash $dll).Hash -ne $expected -or !(Test-Path "$runtime/LICENSE") -or !(Test-Path "$runtime/ThirdPartyNotices.txt")) {
        New-Item -ItemType Directory -Force $runtime | Out-Null
        $url = 'https://files.pythonhosted.org/packages/a9/3e/27039badc39a1b01628b6b40b1ff1bf4a886e6dfb2f311c483606b7c86f7/onnxruntime-1.32.0-cp312-cp312-win_amd64.whl'
        $archive = "target/ort-$PID.zip"
        try {
            curl.exe -fSL --retry 2 $url -o $archive
            if ($LASTEXITCODE -ne 0 -or (Get-FileHash $archive).Hash -ne 'efe7456952c243a05a53d5b8732953625144642c2f3989094277f6217f0c0c40') { throw 'Runtime download failed' }
            Add-Type -AssemblyName System.IO.Compression.FileSystem
            $zip = [IO.Compression.ZipFile]::OpenRead((Resolve-Path $archive).Path)
            try {
                foreach ($part in 'capi/onnxruntime.dll','LICENSE','ThirdPartyNotices.txt') {
                    $target = Join-Path (Resolve-Path $runtime).Path (Split-Path $part -Leaf)
                    [IO.Compression.ZipFileExtensions]::ExtractToFile($zip.GetEntry("onnxruntime/$part"),$target,$true)
                }
            } finally { $zip.Dispose() }
        } finally { if (Test-Path $archive) { Remove-Item -LiteralPath $archive } }
    }
    if ((Get-FileHash $dll).Hash -ne $expected) { throw 'Unexpected CPU runtime' }
    # Keep the archive independent of local settings and untracked build outputs.
    $deps = cargo metadata --locked --format-version 1 --filter-platform x86_64-pc-windows-msvc | ConvertFrom-Json
    if ($LASTEXITCODE -ne 0 -or !$deps.packages) { throw 'Cannot enumerate Rust dependencies' }
    $notice = [Text.StringBuilder]::new()
    foreach ($dep in ($deps.packages | Where-Object source | Sort-Object name,version)) {
        [void]$notice.AppendLine("=== $($dep.name) $($dep.version) | $($dep.license) ===")
        [void]$notice.AppendLine("https://crates.io/crates/$($dep.name)/$($dep.version)")
        $files = Get-ChildItem -LiteralPath (Split-Path $dep.manifest_path) -File | Where-Object Name -Match '^(LICENSE|LICENCE|COPYING|NOTICE)'
        # The published crate omits LICENSE. Use the copy from its exact upstream commit.
        if (!$files -and $dep.name -eq 'usearch' -and $dep.version -eq '2.26.6') {
            $files = Get-Item -LiteralPath 'LICENSE-usearch'
        }
        if (!$files) { throw "Missing license for $($dep.name)" }
        foreach ($file in $files) {
            [void]$notice.AppendLine($file.Name)
            [void]$notice.AppendLine([IO.File]::ReadAllText($file.FullName))
        }
    }
    [IO.File]::WriteAllText((Join-Path $PWD 'target/RUST-NOTICES.txt'), $notice.ToString())
    $stage = Join-Path $PWD ("target/release-package-" + [guid]::NewGuid().ToString("N"))
    New-Item -ItemType Directory "$stage/okctx-runtime","$stage/okf" -Force | Out-Null
    Copy-Item "$runtime/onnxruntime.dll","$runtime/LICENSE","$runtime/ThirdPartyNotices.txt" "$stage/okctx-runtime"
    New-Item -ItemType Directory "$stage/bench" | Out-Null
    New-Item -ItemType Directory "$stage/bench/qa" | Out-Null
    Copy-Item 'bench/trigram.py','bench/trigram-mac.csv','bench/trigram-linux.csv','bench/trigram-win.csv','bench/unix-mac.csv','bench/nested-mac.csv','bench/unix-linux.csv','bench/nested-linux.csv','bench/workers-mac.csv','bench/workers-win.csv','bench/grep_compare.py','bench/grep-win.csv','bench/grep-mac.csv','bench/local_search.py','bench/local-search.csv','bench/dev-tasks.csv','bench/dev_tasks.py','bench/QA.md' "$stage/bench"
    foreach ($script in 'answer','fixture','judge','links','pack','report','route','run','startup') {
        Copy-Item "bench/qa_$script.py" "$stage/bench"
    }
    foreach ($data in 'answers','kq','large','links','route-fresh','route-new','route-old','route-replay','startup') {
        Copy-Item "bench/qa/$data.csv" "$stage/bench/qa"
    }
    Copy-Item 'bench/wiki.svg','bench/wiki-ko.svg','bench/speed.csv','bench/lookup.csv','bench/evidence.csv','bench/evidence.py','bench/evidence_report.py','bench/methods.csv','bench/system.csv','bench/methods.py','bench/methods_report.py','bench/cases.txt','bench/cases.en.txt' "$stage/bench"
    # Include the reader guides linked from the two READMEs, independent of the compiled agent instructions.
    New-Item -ItemType Directory -Path "$stage/docs" | Out-Null
    foreach ($page in 'index','Start','Agents','Context','Capture','Search','Decision','Evidence','CLI','Audit') {
        Copy-Item "docs/$page.md","docs/$page-KO.md" -Destination "$stage/docs"
    }
    Copy-Item 'okf/index.md','okf/search.md','okf/release.md' "$stage/okf"
    Copy-Item 'target/release/okctx.exe','install-models.ps1','install.ps1','README.md','README.ko.md','SETUP.md','INSTALL.md','RELATED.md','LICENSE','GUIDE.md','GUIDE.en.md','INSTALL.ko.md','SECURITY.md','CONTRIBUTING.md','THIRD_PARTY.md','target/RUST-NOTICES.txt' $stage

    Compress-Archive -Path "$stage/*" -DestinationPath target/okctx-win-x64.zip -Force
} finally { Pop-Location }
