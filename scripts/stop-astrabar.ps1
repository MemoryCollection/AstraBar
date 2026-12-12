# Stop a running AstraBar so its binaries can be replaced.
#
# The main window is closed with WM_CLOSE on purpose: that path runs the normal
# teardown (restore taskbar work area, re-show shell tray, unregister hotkeys).
# Force-killing astrabar.exe leaves the Windows taskbar hidden.
#
# Helper processes have no teardown of their own, so they are terminated.
#
# Exit 0 = nothing left running, 1 = something survived (files may be locked).

$ErrorActionPreference = 'SilentlyContinue'

Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class AstraBarWin32 {
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    public static extern IntPtr FindWindow(string lpClassName, string lpWindowName);
    [DllImport("user32.dll")]
    public static extern bool PostMessage(IntPtr hWnd, uint Msg, IntPtr wParam, IntPtr lParam);
}
'@

$WM_CLOSE = 0x0010
$MAIN_CLASS = 'AstraBarOverlay'

$main = Get-Process -Name 'astrabar' -ErrorAction SilentlyContinue
if ($main) {
    $hwnd = [AstraBarWin32]::FindWindow($MAIN_CLASS, $null)
    if ($hwnd -ne [IntPtr]::Zero) {
        [AstraBarWin32]::PostMessage($hwnd, $WM_CLOSE, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
        Write-Output '  astrabar.exe        : WM_CLOSE sent'
        for ($i = 0; $i -lt 60; $i++) {
            Start-Sleep -Milliseconds 100
            if (-not (Get-Process -Id $main.Id -ErrorAction SilentlyContinue)) { break }
        }
    } else {
        Write-Output '  astrabar.exe        : main window not found'
    }

    if (Get-Process -Id $main.Id -ErrorAction SilentlyContinue) {
        Stop-Process -Id $main.Id -Force -ErrorAction SilentlyContinue
        Write-Output '  astrabar.exe        : FORCE KILLED - run astrabar-guard.exe if the taskbar is gone'
    } else {
        Write-Output '  astrabar.exe        : closed'
    }
}

foreach ($name in @('astrabar-mail-watch', 'astrabar-settings', 'astrabar-quick-panel', 'astrabar-mail-app', 'astrabar-guard')) {
    $proc = Get-Process -Name $name -ErrorAction SilentlyContinue
    if ($proc) {
        $proc | Stop-Process -Force -ErrorAction SilentlyContinue
        Write-Output ("  {0,-20}: terminated" -f "$name.exe")
    }
}

Start-Sleep -Milliseconds 300

$survivors = @()
foreach ($name in @('astrabar', 'astrabar-guard', 'astrabar-mail-watch', 'astrabar-settings', 'astrabar-quick-panel', 'astrabar-mail-app')) {
    if (Get-Process -Name $name -ErrorAction SilentlyContinue) { $survivors += "$name.exe" }
}

if ($survivors.Count -gt 0) {
    Write-Output ("  still running       : " + ($survivors -join ', '))
    exit 1
}

Write-Output '  all stopped'
exit 0
