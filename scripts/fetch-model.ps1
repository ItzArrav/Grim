# Downloads a ggml whisper model from Hugging Face into .\models
# Usage:
#   .\scripts\fetch-model.ps1                 # default: ggml-small-q5_1.bin (best for English + Hindi)
#   .\scripts\fetch-model.ps1 -Model ggml-base-q5_1.bin
#   .\scripts\fetch-model.ps1 -Model ggml-tiny-q5_1.bin
param(
    [string]$Model = "ggml-small-q5_1.bin",
    [string]$OutDir = (Join-Path $PSScriptRoot "..\models")
)

$ErrorActionPreference = "Stop"
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

$url = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/$Model"
$dest = Join-Path $OutDir $Model

if (Test-Path $dest) {
    Write-Host "already exists: $dest"
    exit 0
}

Write-Host "downloading $Model ..."
$ProgressPreference = "Continue"
Invoke-WebRequest -Uri $url -OutFile $dest -UseBasicParsing
$mb = [math]::Round((Get-Item $dest).Length / 1MB, 1)
Write-Host "saved $dest ($mb MB)"
