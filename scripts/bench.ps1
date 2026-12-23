# Runs grim on a WAV file and reports latency + peak memory (working set).
# Usage: .\scripts\bench.ps1 -Wav testdata\jfk.wav [-Config grim.toml] [-Exe target\release\grim.exe]
param(
    [Parameter(Mandatory = $true)][string]$Wav,
    [string]$Config = "grim.toml",
    [string]$Exe = "target\release\grim.exe"
)

$ErrorActionPreference = "Stop"
$exePath = (Resolve-Path $Exe).Path
$wavPath = (Resolve-Path $Wav).Path
$cfgPath = (Resolve-Path $Config).Path

$psi = New-Object System.Diagnostics.ProcessStartInfo
$psi.FileName = $exePath
$psi.Arguments = "--config `"$cfgPath`" --file `"$wavPath`""
$psi.RedirectStandardOutput = $true
$psi.RedirectStandardError = $true
$psi.UseShellExecute = $false
$psi.WorkingDirectory = (Split-Path $exePath -Parent)

$proc = [System.Diagnostics.Process]::Start($psi)
$stderrTask = $proc.StandardError.ReadToEndAsync()
$stdoutTask = $proc.StandardOutput.ReadToEndAsync()

$peak = 0L
while (-not $proc.HasExited) {
    try {
        $proc.Refresh()
        if ($proc.WorkingSet64 -gt $peak) { $peak = $proc.WorkingSet64 }
    } catch { }
    Start-Sleep -Milliseconds 20
}
$stdout = $stdoutTask.Result
$stderr = $stderrTask.Result

Write-Output $stdout.Trim()
if ($stderr.Trim()) { Write-Output $stderr.Trim() }
Write-Output ("[bench] exit={0} peak working set={1:N1} MB" -f $proc.ExitCode, ($peak / 1MB))
