# Downloads a speech model (Parakeet Unified English GGUF or ggml Whisper) into .\models
# Usage:
#   .\scripts\fetch-model.ps1                                       # default: parakeet-unified-en-0.6b-Q8_0.gguf
#   .\scripts\fetch-model.ps1 -Model ggml-small-q5_1.bin            # multilingual (English + Hindi)
#   .\scripts\fetch-model.ps1 -Model ggml-large-v3-turbo-q5_0.bin
param(
    [string]$Model = "parakeet-unified-en-0.6b-Q8_0.gguf",
    [string]$OutDir = (Join-Path $PSScriptRoot "..\models"),
    [string]$ExpectedSha256 = ""
)

$ErrorActionPreference = "Stop"
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

if ($Model -notmatch '^[A-Za-z0-9._-]+\.(gguf|bin)$') {
    throw "Invalid model filename '$Model' (expected a plain filename ending in .gguf or .bin)"
}

New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$resolvedDir = (Resolve-Path $OutDir).Path
$dest = [System.IO.Path]::GetFullPath((Join-Path $resolvedDir $Model))
if (-not $dest.StartsWith($resolvedDir + [System.IO.Path]::DirectorySeparatorChar, [StringComparison]::OrdinalIgnoreCase)) {
    throw "Destination escapes OutDir: $dest"
}

$knownHashes = @{
    "parakeet-unified-en-0.6b-Q8_0.gguf" = "4B50B6DD862BF6E346929AAF4F5EAACEC003BFA3F56462D6C874B41EF2F38795"
}

$url = if ($Model -like "parakeet-unified-en-*") {
    "https://huggingface.co/handy-computer/parakeet-unified-en-0.6b-gguf/resolve/main/$Model"
} else {
    "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/$Model"
}

if (Test-Path $dest) {
    Write-Host "already exists: $dest"
    exit 0
}

$part = "$dest.part"
Write-Host "downloading $Model ..."
$ProgressPreference = "Continue"
try {
    Invoke-WebRequest -Uri $url -OutFile $part -UseBasicParsing
    $want = if ($ExpectedSha256) { $ExpectedSha256 } else { $knownHashes[$Model] }
    if ($want) {
        $got = (Get-FileHash -Path $part -Algorithm SHA256).Hash
        if ($got -ine $want) {
            throw "SHA-256 mismatch for $Model (expected $want, got $got)"
        }
    }
    Move-Item -Force $part $dest
} catch {
    Remove-Item -Force -ErrorAction SilentlyContinue $part
    throw
}
$mb = [math]::Round((Get-Item $dest).Length / 1MB, 1)
Write-Host "saved $dest ($mb MB)"
