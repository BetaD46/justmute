param(
    [string]$Exe = "$env:LOCALAPPDATA\Temp\jm-test\JustMute.exe",
    [string]$Probe = (Join-Path $PSScriptRoot "..\..\experiments\audio-probe\target\debug\audio-probe.exe")
)

# Dev-only end-to-end exercise of JustMute's own settings window via Win32
# messages (no OS-level mouse/keyboard synthesis). ASCII-only source on purpose.
$ErrorActionPreference = "Stop"
Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class JmUi {
    public delegate bool EnumProc(IntPtr h, IntPtr p);
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc cb, IntPtr p);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassNameW(IntPtr h, StringBuilder sb, int n);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowTextW(IntPtr h, StringBuilder sb, int n);
    [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr h, int id);
    [DllImport("user32.dll")] public static extern IntPtr SendMessageW(IntPtr h, uint msg, IntPtr wp, IntPtr lp);
    [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h, uint msg, IntPtr wp, IntPtr lp);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] public static extern IntPtr GetWindowLongPtrW(IntPtr h, int idx);
    [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr h);

    public static IntPtr FindWindow(uint pid, string classPart, bool visibleOnly) {
        IntPtr found = IntPtr.Zero;
        EnumWindows((h, p) => {
            uint q; GetWindowThreadProcessId(h, out q);
            if (q == pid && (!visibleOnly || IsWindowVisible(h))) {
                var sb = new StringBuilder(256); GetClassNameW(h, sb, 256);
                if (sb.ToString().Contains(classPart)) { found = h; return false; }
            }
            return true;
        }, IntPtr.Zero);
        return found;
    }
    public static string Text(IntPtr h) {
        var sb = new StringBuilder(512); GetWindowTextW(h, sb, 512); return sb.ToString();
    }
}
"@

function Get-JmPid {
    $p = @(Get-Process justmute,justmute-temp -ErrorAction SilentlyContinue) | Select-Object -First 1
    if (-not $p) { throw "JustMute is not running" }
    return [uint32]$p.Id
}
function Find-Settings {
    $r = [JmUi]::FindWindow((Get-JmPid), "SettingsWindow", $true)
    if ($r -eq [IntPtr]::Zero) { throw "Settings window not found" }
    return $r
}
function Find-Overlay { [JmUi]::FindWindow((Get-JmPid), "OverlayWindow", $true) }
function Find-Controller { [JmUi]::FindWindow((Get-JmPid), "ControllerWindow", $false) }
function Get-Child([IntPtr]$win, [int]$id) {
    $h = [JmUi]::GetDlgItem($win, $id)
    if ($h -eq [IntPtr]::Zero) { throw "Control $id not found" }
    return $h
}
function Get-Config {
    $p = Join-Path $env:APPDATA "JustMute\config.json"
    if (-not (Test-Path $p)) { return $null }
    return Get-Content -LiteralPath $p -Raw -Encoding UTF8 | ConvertFrom-Json
}
function Show-Log([int]$n = 8) {
    $p = Join-Path $env:APPDATA "JustMute\justmute.log"
    if (Test-Path $p) { Get-Content -LiteralPath $p -Encoding UTF8 -Tail $n }
}
function Show-EndpointState {
    if (Test-Path -LiteralPath $Probe) {
        & $Probe 2>$null | Select-String -Pattern 'mute state' | Select-Object -First 1
    } else {
        Write-Output "(audio-probe executable not built; endpoint read skipped)"
    }
}

Write-Output "=== 1. Hotkey capture: start, then cancel with Escape ==="
$set = Find-Settings
$hot = Get-Child $set 101
$before = [JmUi]::Text($hot)
Write-Output "hotkey button before: [$before]"
[void][JmUi]::SendMessageW($hot, 0x00F5, [IntPtr]::Zero, [IntPtr]::Zero)  # BM_CLICK
Start-Sleep -Milliseconds 350
$during = [JmUi]::Text($hot)
Write-Output "hotkey button during capture: [$during] (changed=$($during -ne $before))"
[void][JmUi]::PostMessageW($hot, 0x0100, [IntPtr]0x1B, [IntPtr]::Zero)  # WM_KEYDOWN VK_ESCAPE
Start-Sleep -Milliseconds 450
$after = [JmUi]::Text($hot)
Write-Output "hotkey button after cancel: [$after] (restored=$($after -eq $before))"
Show-Log 4

Write-Output "=== 2. Save: cues off, click-through on, volume 80%, opacity 85% ==="
$cues = Get-Child $set 103
$through = Get-Child $set 107
$vol = Get-Child $set 104
$opac = Get-Child $set 108
$save = Get-Child $set 1
[void][JmUi]::SendMessageW($cues, 0x00F5, [IntPtr]::Zero, [IntPtr]::Zero)     # BM_CLICK -> uncheck
[void][JmUi]::SendMessageW($through, 0x00F5, [IntPtr]::Zero, [IntPtr]::Zero)  # BM_CLICK -> check
[void][JmUi]::SendMessageW($vol, 0x014E, [IntPtr]2, [IntPtr]::Zero)           # CB_SETCURSEL 2 (80%)
[void][JmUi]::SendMessageW($opac, 0x0405, [IntPtr]1, [IntPtr]85)              # TBM_SETPOS (85%)
[void][JmUi]::SendMessageW($set, 0x0114, [IntPtr]::Zero, $opac)               # WM_HSCROLL
[void][JmUi]::SendMessageW($save, 0x00F5, [IntPtr]::Zero, [IntPtr]::Zero)    # BM_CLICK -> save
Start-Sleep -Milliseconds 800
$settingsGone = -not [JmUi]::IsWindow($set)
Write-Output "settings destroyed after save: $settingsGone"
$ov = Find-Overlay
$ex = [JmUi]::GetWindowLongPtrW($ov, -20).ToInt64()
Write-Output ("overlay exstyle=0x{0:X} click-through(0x20)={1}" -f $ex, (($ex -band 0x20) -ne 0))
$cfg = Get-Config
if ($null -eq $cfg) { Write-Output "CONFIG MISSING" } else {
    Write-Output "config: cues=$($cfg.cues_enabled) clickthrough=$($cfg.overlay_click_through) volume=$($cfg.cue_volume) opacity=$($cfg.overlay_opacity) hotkeyVk=$($cfg.hotkey.vk)"
}
Show-Log 5

Write-Output "=== 3. Reopen settings via second-instance broadcast, verify, then Cancel ==="
& $Exe | Out-Null
Start-Sleep -Milliseconds 850
$set = Find-Settings
$cfgBefore = Get-Content (Join-Path $env:APPDATA "JustMute\config.json") -Raw -Encoding UTF8
Write-Output "reopened settings: $($set -ne [IntPtr]::Zero)"
$hot = Get-Child $set 101
$cues = Get-Child $set 103
$through = Get-Child $set 107
$vol = Get-Child $set 104
$opac = Get-Child $set 108
$checks = @(
    [JmUi]::SendMessageW($cues, 0x00F0, [IntPtr]::Zero, [IntPtr]::Zero).ToInt64(),    # BM_GETCHECK
    [JmUi]::SendMessageW($through, 0x00F0, [IntPtr]::Zero, [IntPtr]::Zero).ToInt64(),
    [JmUi]::SendMessageW($vol, 0x0147, [IntPtr]::Zero, [IntPtr]::Zero).ToInt64(),     # CB_GETCURSEL
    [JmUi]::SendMessageW($opac, 0x0400, [IntPtr]::Zero, [IntPtr]::Zero).ToInt64()      # TBM_GETPOS
)
Write-Output "reopened controls: cues=$($checks[0]) clickthrough=$($checks[1]) volumeIdx=$($checks[2]) opacity=$($checks[3])"
$cancel = Get-Child $set 2
[void][JmUi]::SendMessageW($cancel, 0x00F5, [IntPtr]::Zero, [IntPtr]::Zero)
Start-Sleep -Milliseconds 500
Write-Output "settings destroyed after cancel: $(-not [JmUi]::IsWindow($set))"
$cfgAfter = Get-Content (Join-Path $env:APPDATA "JustMute\config.json") -Raw -Encoding UTF8
Write-Output "config unchanged after cancel: $($cfgBefore -eq $cfgAfter)"

Write-Output "=== 4. Hotkey / tray message branches (cues are off) ==="
$ctl = Find-Controller
[void][JmUi]::PostMessageW($ctl, 0x0312, [IntPtr]0x4A4D, [IntPtr]::Zero)  # WM_HOTKEY
Start-Sleep -Milliseconds 700
$cfg = Get-Config
Write-Output "after WM_HOTKEY -> cues off so state checked via log; endpoint should be muted"
Show-EndpointState
Show-Log 3
[void][JmUi]::PostMessageW($ctl, 0x8001, [IntPtr]1, [IntPtr]0x0202)       # tray icon left-up
Start-Sleep -Milliseconds 700
Show-EndpointState
Show-Log 3

Write-Output "=== 5. Overlay ignores clicks while click-through; restore interactive + cues ==="
$ov = Find-Overlay
$beforeLen = (Get-Content (Join-Path $env:APPDATA "JustMute\justmute.log") -Encoding UTF8).Count
[void][JmUi]::PostMessageW($ov, 0x0201, [IntPtr]::Zero, [IntPtr]::Zero)  # WM_LBUTTONDOWN
[void][JmUi]::PostMessageW($ov, 0x0202, [IntPtr]::Zero, [IntPtr]::Zero)  # WM_LBUTTONUP
Start-Sleep -Milliseconds 600
$newLines = (Get-Content (Join-Path $env:APPDATA "JustMute\justmute.log") -Encoding UTF8) | Select-Object -Skip $beforeLen
Write-Output "click-through click produced toggle log line: $(@($newLines | Where-Object { $_ -match 'overlay' }).Count -gt 0)"

& $Exe | Out-Null
Start-Sleep -Milliseconds 850
$set = Find-Settings
$cues = Get-Child $set 103
$through = Get-Child $set 107
$vol = Get-Child $set 104
$opac = Get-Child $set 108
$save = Get-Child $set 1
[void][JmUi]::SendMessageW($through, 0x00F5, [IntPtr]::Zero, [IntPtr]::Zero)  # uncheck click-through
[void][JmUi]::SendMessageW($cues, 0x00F5, [IntPtr]::Zero, [IntPtr]::Zero)     # re-enable cues
[void][JmUi]::SendMessageW($vol, 0x014E, [IntPtr]1, [IntPtr]::Zero)           # 55%
[void][JmUi]::SendMessageW($opac, 0x0405, [IntPtr]1, [IntPtr]94)              # TBM_SETPOS 94%
[void][JmUi]::SendMessageW($set, 0x0114, [IntPtr]::Zero, $opac)               # WM_HSCROLL
[void][JmUi]::SendMessageW($save, 0x00F5, [IntPtr]::Zero, [IntPtr]::Zero)
Start-Sleep -Milliseconds 800
$ov = Find-Overlay
$ex = [JmUi]::GetWindowLongPtrW($ov, -20).ToInt64()
Write-Output ("after restore: overlay exstyle=0x{0:X} click-through={1}" -f $ex, (($ex -band 0x20) -ne 0))
$cfg = Get-Config
Write-Output "config: cues=$($cfg.cues_enabled) clickthrough=$($cfg.overlay_click_through) volume=$($cfg.cue_volume) opacity=$($cfg.overlay_opacity)"

Write-Output "=== 6. Overlay click while interactive (posted mouse messages) ==="
$beforeLen = (Get-Content (Join-Path $env:APPDATA "JustMute\justmute.log") -Encoding UTF8).Count
[void][JmUi]::PostMessageW($ov, 0x0201, [IntPtr]::Zero, [IntPtr]::Zero)
[void][JmUi]::PostMessageW($ov, 0x0202, [IntPtr]::Zero, [IntPtr]::Zero)
Start-Sleep -Milliseconds 900
$newLines = (Get-Content (Join-Path $env:APPDATA "JustMute\justmute.log") -Encoding UTF8) | Select-Object -Skip $beforeLen
Write-Output "overlay click log lines:"
$newLines | ForEach-Object { Write-Output "  $_" }
Show-EndpointState
Write-Output "DONE"
