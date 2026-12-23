# Repairs UTF-8 text that was double-encoded through Windows-1252 (e.g. "â€¦" -> "…"),
# then rewrites Rust sources as pure ASCII: comments get ASCII equivalents, code gets
# \u{...} escapes. Keeps the sources immune to toolchains that mangle non-ASCII text.
$ErrorActionPreference = "Stop"
$root = Join-Path $PSScriptRoot "..\src"

$enc1252 = [Text.Encoding]::GetEncoding(1252)
$rev = [System.Collections.Generic.Dictionary[string, byte]]::new([StringComparer]::Ordinal)
for ($b = 0; $b -le 255; $b++) {
    $ch = [string]$enc1252.GetString([byte[]]@($b))
    if ($ch.Length -eq 1 -and -not $rev.ContainsKey($ch)) { $rev[$ch] = [byte]$b }
}
$strict = New-Object System.Text.UTF8Encoding($false, $true)

function Get-Byte([char]$ch) {
    $key = [string]$ch
    if ($rev.ContainsKey($key)) { return $rev[$key] }
    return [byte]([int]$ch -band 0xFF)
}

Get-ChildItem $root -Recurse -Filter *.rs | ForEach-Object {
    $file = $_.FullName
    $bytes = [IO.File]::ReadAllBytes($file)
    $text = [Text.Encoding]::UTF8.GetString($bytes)
    if ($text.Length -gt 0 -and $text[0] -eq [char]0xFEFF) { $text = $text.Substring(1) }

    $sb = New-Object System.Text.StringBuilder
    $run = New-Object System.Collections.Generic.List[char]
    $flush = {
        if ($run.Count -ge 2) {
            $rb = New-Object 'System.Collections.Generic.List[byte]'
            foreach ($c in $run) { $rb.Add((Get-Byte $c)) }
            try {
                $decoded = $strict.GetString($rb.ToArray())
                [void]$sb.Append($decoded)
                return
            } catch { }
        }
        foreach ($c in $run) { [void]$sb.Append($c) }
    }
    foreach ($ch in $text.ToCharArray()) {
        $code = [int]$ch
        $eligible = $code -gt 127 -and ($rev.ContainsKey([string]$ch) -or $code -le 255)
        if ($eligible) {
            $run.Add($ch)
        } else {
            & $flush
            $run.Clear()
            [void]$sb.Append($ch)
        }
    }
    & $flush

    $text = $sb.ToString()

    # ── ASCII pass ──
    $commentMap = @{
        [char]0x2026 = '...'; [char]0x2500 = '-'; [char]0x00B7 = '-'; [char]0x2192 = '->'
        [char]0x00D7 = 'x';   [char]0x201C = '"'; [char]0x201D = '"'; [char]0x2018 = "'"
        [char]0x2019 = "'";   [char]0x2013 = '-'; [char]0x2014 = '-'; [char]0x2265 = '>='
        [char]0x2264 = '<=';  [char]0x00B0 = 'deg'; [char]0x00BB = '>'; [char]0x2550 = '='
        [char]0x2304 = 'v';   [char]0x203A = '>'; [char]0x2016 = '|'; [char]0x20B9 = 'Rs'
    }
    $lines = $text -split "`n"
    for ($li = 0; $li -lt $lines.Count; $li++) {
        $line = $lines[$li]
        $isComment = $line.TrimStart().StartsWith('//')
        $lineSb = New-Object System.Text.StringBuilder
        foreach ($ch in $line.ToCharArray()) {
            if ([int]$ch -le 127) { [void]$lineSb.Append($ch); continue }
            if ($isComment -and $commentMap.ContainsKey($ch)) { [void]$lineSb.Append($commentMap[$ch]); continue }
            if ($isComment) { continue }
            [void]$lineSb.Append(('\u{' + ('{0:x}' -f [int]$ch) + '}'))
        }
        $lines[$li] = $lineSb.ToString()
    }
    $out = $lines -join "`n"

    if ($out -ne $text) {
        [IO.File]::WriteAllText($file, $out, (New-Object System.Text.UTF8Encoding($false)))
        Write-Output ("rewrote " + $_.Name)
    }
    $left = [regex]::Matches($out, '[^\x00-\x7F]')
    if ($left.Count -gt 0) {
        Write-Output ("  still non-ascii in " + $_.Name + ": " + $left.Count)
    }
}
