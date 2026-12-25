param(
    [ValidateSet("", "midnight", "daylight", "aurora")]
    [string]$Theme = "",
    [ValidateSet("", "off", "halo", "fill", "both")]
    [string]$Level = "",
    [ValidateRange(-1, 25)]
    [int]$CornerRadius = -1,
    [switch]$ResetRadius,
    [switch]$Cancel,
    [int]$HoldMs = 0,
    [string]$Exe = (Join-Path $PSScriptRoot "..\..\dist\JustMute.exe")
)

# Dev-only end-to-end check of the theme / loudness-visualisation controls in
# the real settings window. It uses Win32 messages only (no synthetic mouse or
# keyboard input) and prints the resulting config. ASCII-only source for
# Windows PowerShell 5.1 compatibility.
$ErrorActionPreference = "Stop"
Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class JmLook {
    public delegate bool EnumProc(IntPtr h, IntPtr p);
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc cb, IntPtr p);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassNameW(IntPtr h, StringBuilder sb, int n);
    [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr h, int id);
    [DllImport("user32.dll")] public static extern IntPtr SendMessageW(IntPtr h, uint msg, IntPtr wp, IntPtr lp);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr SendMessageW(IntPtr h, uint msg, IntPtr wp, StringBuilder lp);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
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
    public static string ComboText(IntPtr combo, int index) {
        var sb = new StringBuilder(512);
        SendMessageW(combo, 0x0148, (IntPtr)index, sb); // CB_GETLBTEXT
        return sb.ToString();
    }
    public static int ComboSel(IntPtr combo) {
        return SendMessageW(combo, 0x0147, IntPtr.Zero, IntPtr.Zero).ToInt32(); // CB_GETCURSEL
    }
    public static void ComboSelect(IntPtr combo, int index) {
        SendMessageW(combo, 0x014E, (IntPtr)index, IntPtr.Zero); // CB_SETCURSEL
    }
    public static void Click(IntPtr h) {
        SendMessageW(h, 0x00F5, IntPtr.Zero, IntPtr.Zero); // BM_CLICK
    }
    public static int SliderPos(IntPtr h) {
        return SendMessageW(h, 0x0400, IntPtr.Zero, IntPtr.Zero).ToInt32(); // TBM_GETPOS == WM_USER
    }
    public static void SliderSet(IntPtr h, int value) {
        SendMessageW(h, 0x0405, (IntPtr)1, (IntPtr)value); // TBM_SETPOS, redraw=1
    }
    public static void NotifyThemeChange(IntPtr settings, int comboId) {
        // WM_COMMAND with CBN_SELCHANGE (1) in the high word, control id in low word.
        SendMessageW(settings, 0x0111, (IntPtr)((1 << 16) | comboId), IntPtr.Zero);
    }
    public static void NotifyScroll(IntPtr settings, IntPtr slider) {
        SendMessageW(settings, 0x0114, IntPtr.Zero, slider); // WM_HSCROLL
    }
}
"@

$themeKeys = @("midnight", "daylight", "aurora")
$levelKeys = @("off", "halo", "fill", "both")

function Get-JmPid {
    $p = @(Get-Process justmute -ErrorAction SilentlyContinue) | Select-Object -First 1
    if (-not $p) { return $null }
    return [uint32]$p.Id
}
function Find-Settings([uint32]$procId) {
    return [JmLook]::FindWindow($procId, "SettingsWindow", $true)
}

$pidNow = Get-JmPid
if (-not $pidNow) {
    Start-Process -FilePath $Exe | Out-Null
    Start-Sleep -Milliseconds 1600
    $pidNow = Get-JmPid
}
if (-not $pidNow) { throw "JustMute is not running" }
$settings = Find-Settings $pidNow
if ($settings -eq [IntPtr]::Zero) {
    # No visible settings window: a second launch brings the existing instance
    # to the settings dialog without starting another process.
    & $Exe | Out-Null
    Start-Sleep -Milliseconds 1000
    $settings = Find-Settings $pidNow
}
if ($settings -eq [IntPtr]::Zero) { throw "JustMute settings window not found" }

$themeCombo = [JmLook]::GetDlgItem($settings, 112)
$levelCombo = [JmLook]::GetDlgItem($settings, 113)
$radiusSlider = [JmLook]::GetDlgItem($settings, 114)
$radiusReset = [JmLook]::GetDlgItem($settings, 115)
if ($themeCombo -eq [IntPtr]::Zero -or $levelCombo -eq [IntPtr]::Zero -or $radiusSlider -eq [IntPtr]::Zero) {
    throw "Theme (112), level (113) or radius slider (114) not found - old build?"
}
$saveBtn = [JmLook]::GetDlgItem($settings, 1)
$cancelBtn = [JmLook]::GetDlgItem($settings, 2)

Write-Output "=== current appearance controls ==="
foreach ($i in 0..2) {
    Write-Output ("theme[{0}] = {1}" -f $i, [JmLook]::ComboText($themeCombo, $i))
}
foreach ($i in 0..3) {
    Write-Output ("level[{0}] = {1}" -f $i, [JmLook]::ComboText($levelCombo, $i))
}
Write-Output ("selected: theme={0} level={1}" -f [JmLook]::ComboSel($themeCombo), [JmLook]::ComboSel($levelCombo))
Write-Output ("radius slider before: {0} DIP" -f [JmLook]::SliderPos($radiusSlider))

$cfgPath = Join-Path $env:APPDATA "JustMute\config.json"
$before = if (Test-Path -LiteralPath $cfgPath) { Get-Content -LiteralPath $cfgPath -Raw -Encoding UTF8 } else { "" }

if ($Theme) {
    $idx = [Array]::IndexOf($themeKeys, $Theme)
    [JmLook]::ComboSelect($themeCombo, $idx)
    # A real combo selection sends CBN_SELCHANGE; replay it so the theme's
    # default radius is adopted into the slider just like for a user.
    [JmLook]::NotifyThemeChange($settings, 112)
    Start-Sleep -Milliseconds 100
    Write-Output "selected theme -> $Theme ($idx)"
    Write-Output ("slider after theme change -> {0} DIP" -f [JmLook]::SliderPos($radiusSlider))
}
if ($Level) {
    $idx = [Array]::IndexOf($levelKeys, $Level)
    [JmLook]::ComboSelect($levelCombo, $idx)
    Write-Output "selected level -> $Level ($idx)"
}
if ($CornerRadius -ge 0) {
    [JmLook]::SliderSet($radiusSlider, $CornerRadius)
    [JmLook]::NotifyScroll($settings, $radiusSlider)
    Start-Sleep -Milliseconds 100
    Write-Output ("selected corner radius -> {0} DIP (slider now {1})" -f $CornerRadius, [JmLook]::SliderPos($radiusSlider))
}
if ($ResetRadius) {
    [JmLook]::Click($radiusReset)
    Start-Sleep -Milliseconds 100
    Write-Output ("clicked theme-default radius -> slider now {0} DIP" -f [JmLook]::SliderPos($radiusSlider))
}
if ($HoldMs -gt 0) {
    # Optional pause so an external screenshot tool can see the live-painted
    # label while the slider is at its new value (before Save/Cancel).
    Start-Sleep -Milliseconds $HoldMs
}

if ($Cancel) {
    [JmLook]::Click($cancelBtn)
    Start-Sleep -Milliseconds 500
    $after = if (Test-Path -LiteralPath $cfgPath) { Get-Content -LiteralPath $cfgPath -Raw -Encoding UTF8 } else { "" }
    Write-Output ("settings closed by Cancel: {0}" -f (-not [JmLook]::IsWindow($settings)))
    Write-Output ("config unchanged after Cancel: {0}" -f ($before -eq $after))
    exit 0
}

[JmLook]::Click($saveBtn)
Start-Sleep -Milliseconds 700
Write-Output ("settings closed by Save: {0}" -f (-not [JmLook]::IsWindow($settings)))
if (Test-Path -LiteralPath $cfgPath) {
    $cfg = Get-Content -LiteralPath $cfgPath -Raw -Encoding UTF8 | ConvertFrom-Json
    $radiusCfg = if ($null -eq $cfg.overlay_corner_radius) { "<null: theme default>" } else { "$($cfg.overlay_corner_radius) DIP" }
    Write-Output ("config: theme={0} level={1} radius={2} opacity={3} clickthrough={4}" -f $cfg.overlay_theme, $cfg.overlay_level_visualization, $radiusCfg, $cfg.overlay_opacity, $cfg.overlay_click_through)
} else {
    Write-Output "CONFIG MISSING"
}
