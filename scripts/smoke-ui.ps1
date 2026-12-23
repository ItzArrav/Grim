# End-to-end smoke test for the on-demand dashboard (dev helper):
#   start hidden -> open via second instance -> close window -> reopen via second instance -> quit.
param(
    [string]$Exe = ".\target\debug\grim.exe"
)
$ErrorActionPreference = "Stop"
Add-Type -TypeDefinition @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public class Smoke {
  [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr ctx);
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc cb, IntPtr l);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint msg, IntPtr w, IntPtr l);
  public static IntPtr FindDashboard(uint want) {
    IntPtr found = IntPtr.Zero; long best = 0;
    EnumWindows((h, l) => {
      uint pid; GetWindowThreadProcessId(h, out pid);
      if (pid == want && IsWindowVisible(h)) {
        var t = new StringBuilder(256); GetWindowText(h, t, 256);
        var c = new StringBuilder(256); GetClassName(h, c, 256);
        RECT r; GetWindowRect(h, out r);
        long area = (long)(r.Right - r.Left) * (r.Bottom - r.Top);
        if (t.ToString() == "Grim" && c.ToString() == "Window Class" && area > best) { best = area; found = h; }
      }
      return true;
    }, IntPtr.Zero);
    return found;
  }
}
'@
[Smoke]::SetProcessDpiAwarenessContext([IntPtr](-4)) | Out-Null

function Get-Ws($proc) { $proc.Refresh(); [math]::Round($proc.WorkingSet64 / 1MB, 1) }

Get-Process grim -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Milliseconds 600
$p = Start-Process -FilePath $Exe -PassThru -RedirectStandardOutput "$env:TEMP\grim-smoke-out.log" -RedirectStandardError "$env:TEMP\grim-smoke-err.log"
Start-Sleep -Seconds 4
"1) started hidden: ws=$((Get-Ws $p)) MB, dashboard=$([bool]([Smoke]::FindDashboard([uint32]$p.Id)))"

& $Exe
Start-Sleep -Seconds 5
$h = [Smoke]::FindDashboard([uint32]$p.Id)
"2) second instance -> dashboard=$([bool]$h), ws=$((Get-Ws $p)) MB"
if ($h -eq [IntPtr]::Zero) { throw "dashboard did not open" }

[Smoke]::PostMessage($h, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null   # WM_CLOSE
Start-Sleep -Seconds 4
"3) after close: dashboard=$([bool]([Smoke]::FindDashboard([uint32]$p.Id))), ws=$((Get-Ws $p)) MB"

& $Exe
Start-Sleep -Seconds 5
"4) reopened: dashboard=$([bool]([Smoke]::FindDashboard([uint32]$p.Id))), ws=$((Get-Ws $p)) MB"

Stop-Process -Id $p.Id -Force
"5) stopped. stderr tail:"
Get-Content "$env:TEMP\grim-smoke-err.log" -ErrorAction SilentlyContinue | Select-Object -Last 8
