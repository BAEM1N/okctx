[CmdletBinding()]
param([ValidateSet('gemma','qwen','both')][string]$Model = 'gemma')
$ErrorActionPreference = 'Stop'
$root = if ($env:OKCTX_MODELS) { $env:OKCTX_MODELS } else { Join-Path $HOME '.okctx/models' }
$models = @{
    gemma = @{
        repo = 'embeddinggemma-2-ONNX/resolve/daa72c51243991dfcaf9f9137d2c573d8f7790c0'
        files = @(
            @{ sha256 = '4D777EF5BDC1AA36227ABDFB77C3E49E7B9C892D16E1B6BDA41C393504828BE4'; path = 'tokenizer.json' }
            @{ sha256 = 'D06EDD601F851C633A2519304CBEB8DC6170D7CEB61B436625C17FB9B6E74953'; path = 'onnx/model_quantized.onnx' }
            @{ sha256 = '278A7FF1248C3618E4BD11A607FC54F7BDC7778854230F3956D3F86BD9DB4F3B'; path = 'onnx/model_quantized.onnx_data' }
        )
    }
    qwen = @{
        repo = 'Qwen3-Embedding-0.6B-ONNX/resolve/c25a394dd583836952667c12f008335071b3f43d'
        files = @(
            @{ sha256 = 'DEF76FB086971C7867B829C23A26261E38D9D74E02139253B38AEB9DF8B4B50A'; path = 'tokenizer.json' }
            @{ sha256 = '87CD124E0EF1FD1F223EBC283EFCCBAEAC386D0B08344701C46975D0657B591F'; path = 'onnx/model_quantized.onnx' }
        )
    }
}
foreach ($name in 'gemma','qwen') {
    if ($Model -ne 'both' -and $Model -ne $name) { continue }
    $dir = Join-Path $root $name
    New-Item -ItemType Directory -Path $dir -Force | Out-Null
    foreach ($item in $models[$name].files) {
        $dest = Join-Path $dir (Split-Path $item.path -Leaf)
        if (Test-Path -LiteralPath $dest) {
            if ((Get-FileHash -LiteralPath $dest).Hash -ne $item.sha256) { throw "Unexpected existing file: $dest" }
        } else {
            $temp = "$dest.$PID.part"
            try {
                $url = "https://huggingface.co/onnx-community/$($models[$name].repo)/$($item.path)"
                curl.exe --fail --location --retry 2 --output $temp $url
                if ($LASTEXITCODE -ne 0 -or (Get-FileHash -LiteralPath $temp).Hash -ne $item.sha256) { throw "Download or hash failed: $dest" }
                Move-Item -LiteralPath $temp -Destination $dest
            } finally {
                if (Test-Path -LiteralPath $temp) { Remove-Item -LiteralPath $temp }
            }
        }
    }
    Write-Output "$name verified"
}
