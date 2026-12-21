# Does something with a test copy's window, then prints its state as JSON:
#   window.ps1 -Id <process id> [-Do move|maximize|restore] [-Rect l,t,w,h] [-Hit "x,y x,y"]
# Hit: points (pixels from the window's top left) to ask Windows about.
param([int]$Id, [string]$Do, [string]$Rect, [string]$Hit)
$ErrorActionPreference = "Stop"
Add-Type @"
using System; using System.Runtime.InteropServices;
public static class W {
  public struct RECT { public int L, T, R, B; }
  [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr c);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr h, int x, int y, int w, int t, bool r);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int c);
  [DllImport("user32.dll")] public static extern bool IsZoomed(IntPtr h);
  [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr SendMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
}
"@
[void][W]::SetThreadDpiAwarenessContext([IntPtr]-4)
$h = (Get-Process -Id $Id).MainWindowHandle
switch ($Do) {
  "move" { $n = $Rect.Split(","); [void][W]::MoveWindow($h, $n[0], $n[1], $n[2], $n[3], $true) }
  "maximize" { [void][W]::ShowWindow($h, 3) }
  "restore" { [void][W]::ShowWindow($h, 9) }
}
Start-Sleep -Milliseconds 300
$r = New-Object W+RECT; $c = New-Object W+RECT
[void][W]::GetWindowRect($h, [ref]$r); [void][W]::GetClientRect($h, [ref]$c)
$hits = @()
if ($Hit) {
  $hits = @($Hit.Split(" ") | ForEach-Object {
    $p = $_.Split(","); $x = $r.L + [int]$p[0]; $y = $r.T + [int]$p[1]
    [int][W]::SendMessageW($h, 0x84, [IntPtr]::Zero, [IntPtr](($y -shl 16) -bor ($x -band 0xFFFF)))
  })
}
@{ rect = @($r.L, $r.T, ($r.R - $r.L), ($r.B - $r.T)); client = @($c.R, $c.B); maximized = [W]::IsZoomed($h)
   scale = [W]::GetDpiForWindow($h) / 96; hits = $hits } | ConvertTo-Json -Compress
