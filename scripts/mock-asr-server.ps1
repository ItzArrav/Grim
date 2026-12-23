# Minimal OpenAI-compatible /audio/transcriptions mock for testing the cloud engine offline.
# Usage: powershell -File scripts/mock-asr-server.ps1 -Port 8765 -Requests 1
param(
    [int]$Port = 8765,
    [int]$Requests = 1,
    [string]$Log = "$env:TEMP\mock-asr.log"
)
$ErrorActionPreference = "Stop"
$listener = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback, $Port)
$listener.Start()
"listening on $Port" | Out-File $Log -Encoding utf8
try {
    for ($i = 0; $i -lt $Requests; $i++) {
        $client = $listener.AcceptTcpClient()
        $stream = $client.GetStream()

        # read the request head byte by byte so no body bytes are buffered away
        $head = New-Object System.Collections.Generic.List[byte]
        $one = New-Object byte[] 1
        while ($true) {
            $n = $stream.Read($one, 0, 1)
            if ($n -le 0) { break }
            $head.Add($one[0])
            $c = $head.Count
            if ($c -ge 4 -and $head[$c-1] -eq 10 -and $head[$c-2] -eq 13 -and $head[$c-3] -eq 10 -and $head[$c-4] -eq 13) { break }
        }
        $lines = [Text.Encoding]::ASCII.GetString($head.ToArray()) -split "`r`n" | Where-Object { $_ -ne "" }
        $headers = @{}
        if ($lines.Count -gt 1) {
            foreach ($h in $lines[1..($lines.Count - 1)]) {
                $kv = $h -split ':', 2
                if ($kv.Count -eq 2) { $headers[$kv[0].Trim().ToLower()] = $kv[1].Trim() }
            }
        }
        $len = if ($headers.ContainsKey("content-length")) { [int]$headers["content-length"] } else { 0 }
        $body = New-Object byte[] ([Math]::Max($len, 1))
        $read = 0
        while ($read -lt $len) {
            $n = $stream.Read($body, $read, $len - $read)
            if ($n -le 0) { break }
            $read += $n
        }
        $bodyText = [Text.Encoding]::GetEncoding(28591).GetString($body, 0, $read)
        $auth = if ($headers.ContainsKey("authorization")) { $headers["authorization"] } else { "(none)" }
        $hasFile = $bodyText.Contains('name="file"') -and $bodyText.Contains("audio/wav")
        $hasModel = $bodyText.Contains('name="model"')
        ("request {0}: {1} bytes, auth={2}, file={3}, model={4}" -f $i, $read, $auth, $hasFile, $hasModel) | Out-File $Log -Append -Encoding utf8

        $json = '{"text":"Hello from mock cloud","language":"en"}'
        $respBody = [Text.Encoding]::UTF8.GetBytes($json)
        $respHead = "HTTP/1.1 200 OK`r`nContent-Type: application/json`r`nContent-Length: $($respBody.Length)`r`nConnection: close`r`n`r`n"
        $headBytes = [Text.Encoding]::ASCII.GetBytes($respHead)
        $stream.Write($headBytes, 0, $headBytes.Length)
        $stream.Write($respBody, 0, $respBody.Length)
        $stream.Flush()
        $client.Close()
    }
} finally {
    $listener.Stop()
}
