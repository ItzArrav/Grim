# Runs reproducible WER, CER, RTF, latency, and peak-RSS benchmarks across installed Whisper models.
# Usage: .\scripts\eval-metrics.ps1
$ErrorActionPreference = "Stop"
$base = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$exe = Join-Path $base "dist\grim.exe"
if (-not (Test-Path $exe)) {
    $exe = Join-Path $base "target\release\grim.exe"
}
if (-not (Test-Path $exe)) {
    throw "No release grim.exe found in dist\ or target\release\"
}

function NormWords([string]$s) {
    $clean = ($s.ToLowerInvariant() -replace '[^a-z0-9\s]', ' ') -replace '\s+', ' '
    $t = $clean.Trim()
    if ([string]::IsNullOrEmpty($t)) { return @() }
    return @($t -split ' ')
}

function EditDist($a, $b) {
    $n = $a.Count; $m = $b.Count
    $dp = New-Object 'int[,]' ($n + 1), ($m + 1)
    for ($i = 0; $i -le $n; $i++) { $dp[$i, 0] = $i }
    for ($j = 0; $j -le $m; $j++) { $dp[0, $j] = $j }
    for ($i = 1; $i -le $n; $i++) {
        for ($j = 1; $j -le $m; $j++) {
            $cost = if ($a[$i - 1] -eq $b[$j - 1]) { 0 } else { 1 }
            $del = $dp[($i - 1), $j] + 1
            $ins = $dp[$i, ($j - 1)] + 1
            $sub = $dp[($i - 1), ($j - 1)] + $cost
            $dp[$i, $j] = [Math]::Min($del, [Math]::Min($ins, $sub))
        }
    }
    return $dp[$n, $m]
}

$refs = @(
    @{
        Name = "jfk.wav"
        Text = "And so my fellow Americans, ask not what your country can do for you, ask what you can do for your country."
    },
    @{
        Name = "tts-fillers.wav"
        Text = "Hello Grim. I was thinking maybe we should try the large turbo model today. What do you think?"
    },
    @{
        Name = "tts-long.wav"
        Text = "Hello Grim, this is a longer recording to check that nothing at the end gets cut off. I am going to keep talking for a while so the clip is well over 20 seconds, mentioning apples, oranges, keyboards, microphones and one final word, pineapple."
    }
)

$configs = @(
    @{ Label = "tiny-q5_1 (GPU, beam=5)";     Model = "models/ggml-tiny-q5_1.bin";           Engine = "local";      Gpu = "true";  Beam = 5 },
    @{ Label = "base-q5_1 (GPU, beam=5)";     Model = "models/ggml-base-q5_1.bin";           Engine = "local";      Gpu = "true";  Beam = 5 },
    @{ Label = "base-q8_0 (GPU, beam=5)";     Model = "models/ggml-base-q8_0.bin";           Engine = "local";      Gpu = "true";  Beam = 5 },
    @{ Label = "large-v3-turbo (CPU, beam=5)";Model = "models/ggml-large-v3-turbo-q5_0.bin"; Engine = "local";      Gpu = "false"; Beam = 5 },
    @{ Label = "large-v3-turbo (GPU, beam=5)";Model = "models/ggml-large-v3-turbo-q5_0.bin"; Engine = "local";      Gpu = "true";  Beam = 5 },
    @{ Label = "large-v3-turbo (GPU, beam=1)";Model = "models/ggml-large-v3-turbo-q5_0.bin"; Engine = "fast_local"; Gpu = "true";  Beam = 1 }
)

$tmpCfg = Join-Path $env:TEMP "grim-eval.toml"
$rows = @()

foreach ($cfg in $configs) {
    $modelAbs = (Join-Path $base $cfg.Model) -replace '\\', '/'
    if (-not (Test-Path (Join-Path $base $cfg.Model))) { continue }

    $toml = @"
autostart = false
overlay = false

[hotkey]
trigger = "copilot"
mode = "push_to_talk"

[model]
engine = "$($cfg.Engine)"
path = "$modelAbs"
language = "en"
threads = 8
unload_after_minutes = 0
flash_attn = false
use_gpu = $($cfg.Gpu)
beam_size = $($cfg.Beam)

[audio]
denoise = false

[text]
remove_fillers = false
voice_commands = false
context_aware = false
"@
    Set-Content -Path $tmpCfg -Value $toml

    $totWords = 0; $totWordErr = 0
    $totChars = 0; $totCharErr = 0
    $sumAudio = 0.0; $sumLoad = 0.0; $sumTotal = 0.0
    $maxPeakMb = 0.0

    foreach ($clip in $refs) {
        $wav = Join-Path $base ("testdata\" + $clip.Name)
        $psi = New-Object System.Diagnostics.ProcessStartInfo
        $psi.FileName = $exe
        $psi.Arguments = "--config `"$tmpCfg`" --file `"$wav`""
        $psi.RedirectStandardOutput = $true
        $psi.RedirectStandardError = $true
        $psi.UseShellExecute = $false
        $psi.WorkingDirectory = $base

        $proc = [System.Diagnostics.Process]::Start($psi)
        $outTask = $proc.StandardOutput.ReadToEndAsync()
        $errTask = $proc.StandardError.ReadToEndAsync()
        $peak = 0L
        while (-not $proc.HasExited) {
            try {
                $proc.Refresh()
                if ($proc.WorkingSet64 -gt $peak) { $peak = $proc.WorkingSet64 }
            } catch {}
            Start-Sleep -Milliseconds 15
        }
        $proc.WaitForExit()
        $stdout = $outTask.Result.Trim()
        $lines = $stdout -split "`r?`n"
        $metaLine = ($lines | Where-Object { $_.TrimStart().StartsWith('[grim]') } | Select-Object -Last 1)
        $hypText = (($lines | Where-Object { -not $_.TrimStart().StartsWith('[grim]') }) -join ' ').Trim()

        if ($metaLine -match '([0-9.]+)s audio \| model load ([0-9]+) ms \| transcribe ([0-9]+) ms') {
            $sumAudio += [double]$matches[1]
            $sumLoad += [double]$matches[2]
            $sumTotal += [double]$matches[3]
        }
        $peakMb = $peak / 1MB
        if ($peakMb -gt $maxPeakMb) { $maxPeakMb = $peakMb }

        $rw = NormWords $clip.Text
        $hw = NormWords $hypText
        $totWords += $rw.Count
        $totWordErr += (EditDist $rw $hw)

        $rc = [char[]](($clip.Text.ToLowerInvariant() -replace '\s+', ' ').Trim())
        $hc = [char[]](($hypText.ToLowerInvariant() -replace '\s+', ' ').Trim())
        $totChars += $rc.Count
        $totCharErr += (EditDist $rc $hc)
    }

    $decodeMs = [Math]::Max(1.0, ($sumTotal - $sumLoad))
    $rtf = ($decodeMs / 1000.0) / [Math]::Max(0.01, $sumAudio)
    $wer = (100.0 * $totWordErr) / [Math]::Max(1, $totWords)
    $cer = (100.0 * $totCharErr) / [Math]::Max(1, $totChars)

    $rows += [PSCustomObject]@{
        Config      = $cfg.Label
        WER_pct     = [math]::Round($wer, 2)
        CER_pct     = [math]::Round($cer, 2)
        AvgLoad_ms  = [math]::Round($sumLoad / $refs.Count, 0)
        AvgDecode_ms= [math]::Round($decodeMs / $refs.Count, 0)
        RTF         = [math]::Round($rtf, 3)
        PeakRSS_MB  = [math]::Round($maxPeakMb, 1)
    }
}

Remove-Item $tmpCfg -Force -ErrorAction SilentlyContinue
$rows | Format-Table -AutoSize
$rows | ConvertTo-Json -Depth 3 | Set-Content (Join-Path $base "docs\eval-results.json")
