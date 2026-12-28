# Windows x64: run from the extracted okctx package.
[CmdletBinding()]
param(
    [string]$Destination = (Join-Path $HOME '.cargo/bin'),
    [ValidateSet('off','gemma','qwen','both')][string]$Embedding,
    [ValidateSet('off','jev','gemini','openai','custom')][string]$Decision,
    [string]$DecisionModel,
    [ValidateSet('off','on')][string]$Handoff,
    [ValidateSet('off','on')][string]$Review,
    [ValidateRange(1,16)][int]$Threads,
    [ValidateSet('off','on')][string]$GrepIndex,
    [switch]$Plan,
    [switch]$Yes
)
$ErrorActionPreference = 'Stop'
$opts=@('setup')
if ($Yes) { $opts+='--yes' }
if ($Handoff) { $opts+=@('--handoff',$Handoff) }
if ($Review) { $opts+=@('--review',$Review) }
if ($Embedding) { $opts+=@('--embedding',$Embedding) }
if ($Decision) { $opts+=@('--decision',$Decision) }
if ($DecisionModel) { $opts+=@('--decision-model',$DecisionModel) }
if ($Threads) { $opts+=@('--threads',$Threads) }
if ($GrepIndex) { $opts+=@('--grep-index',$GrepIndex) }
if ($Plan) {
    if ($Yes) {throw 'Choose -Plan or -Yes'}
    & (Join-Path $PSScriptRoot 'okctx.exe') @opts --plan
    if ($LASTEXITCODE -ne 0) {throw 'Preview failed'}
    return
}
New-Item -ItemType Directory -Force $Destination | Out-Null
if ((Resolve-Path $Destination).Path -ne (Resolve-Path $PSScriptRoot).Path) {
    $runtime=Join-Path $Destination 'okctx-runtime'
    New-Item -ItemType Directory -Force $runtime | Out-Null
    Copy-Item "$PSScriptRoot/okctx-runtime/*" -Destination $runtime
    Copy-Item "$PSScriptRoot/okctx.exe","$PSScriptRoot/install-models.ps1" -Destination $Destination
}
& (Join-Path $Destination 'okctx.exe') @opts
if ($LASTEXITCODE -ne 0) {throw 'Setup incomplete. Run okctx setup again.'}
Write-Host "Installed in $Destination. Add this directory to PATH if needed."
