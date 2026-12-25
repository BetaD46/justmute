param(
    [string]$Exe = (Join-Path $PSScriptRoot "..\..\dist\JustMute.exe")
)

# Dev-only end-to-end check for the "Apply" button and the 0-100 % opacity
# slider. It drives the real settings window with Win32 messages, captures the
# real layered overlay from the desktop, and verifies that draft changes do not
# leak until Apply is clicked. The script restores the original radius/opacity
# before exiting and leaves the settings window open for inspection.
$ErrorActionPreference = "Stop"
Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
using System.Text;
using System.Drawing;
using System.Drawing.Imaging;
public static class JmApply {
    public delegate bool EnumProc(IntPtr h, IntPtr p);
    public struct RECT { public int Left, Top, Right, Bottom; }

    [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr v);
    [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc cb, IntPtr p);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetClassNameW(IntPtr h, StringBuilder sb, int n);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetWindowTextW(IntPtr h, StringBuilder sb, int n);
    [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr h, int id);
    [DllImport("user32.dll")] public static extern IntPtr SendMessageW(IntPtr h, uint msg, IntPtr wp, IntPtr lp);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr SendMessageW(IntPtr h, uint msg, IntPtr wp, StringBuilder lp);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr h);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr hdc, uint flags);
    [DllImport("user32.dll")] static extern IntPtr GetWindowLongPtrW(IntPtr h, int idx);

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
    public static RECT Rect(IntPtr h) { RECT r; GetWindowRect(h, out r); return r; }
    public static long ExStyle(IntPtr h) { return GetWindowLongPtrW(h, -20).ToInt64(); }
    public static void Click(IntPtr h) { SendMessageW(h, 0x00F5, IntPtr.Zero, IntPtr.Zero); }
    public static int SliderPos(IntPtr h) { return SendMessageW(h, 0x0400, IntPtr.Zero, IntPtr.Zero).ToInt32(); }
    public static int SliderMin(IntPtr h) { return SendMessageW(h, 0x0401, IntPtr.Zero, IntPtr.Zero).ToInt32(); }
    public static int SliderMax(IntPtr h) { return SendMessageW(h, 0x0402, IntPtr.Zero, IntPtr.Zero).ToInt32(); }
    public static void SliderSet(IntPtr h, int value) { SendMessageW(h, 0x0405, (IntPtr)1, (IntPtr)value); }
    public static void NotifyScroll(IntPtr settings, IntPtr slider) { SendMessageW(settings, 0x0114, IntPtr.Zero, slider); }

    public static long HitTest(IntPtr overlay, int x, int y) {
        uint lp = (uint)((x & 0xFFFF) | ((y & 0xFFFF) << 16));
        return SendMessageW(overlay, 0x0084, IntPtr.Zero, (IntPtr)(int)lp).ToInt64();
    }

    public static bool CaptureWindow(IntPtr h, string path) {
        RECT r; GetWindowRect(h, out r);
        int w = r.Right - r.Left, hh = r.Bottom - r.Top;
        using (var bmp = new Bitmap(w, hh)) {
            using (var g = Graphics.FromImage(bmp)) {
                IntPtr dc = g.GetHdc();
                bool ok = PrintWindow(h, dc, 2);
                g.ReleaseHdc(dc);
                if (!ok) { ok = PrintWindow(h, dc, 0); }
                bmp.Save(path, ImageFormat.Png);
                return ok;
            }
        }
    }
    public static bool CaptureScreen(int x, int y, int w, int h, string path) {
        using (var bmp = new Bitmap(w, h)) {
            using (var g = Graphics.FromImage(bmp)) {
                g.CopyFromScreen(x, y, 0, 0, new Size(w, h), CopyPixelOperation.SourceCopy);
            }
            bmp.Save(path, ImageFormat.Png);
        }
        return true;
    }
    public static double MeanAbsDiff(string a, string b, int x, int y, int w, int h) {
        using (var A = new Bitmap(a))
        using (var B = new Bitmap(b)) {
            double sum = 0; long n = 0;
            for (int j = 0; j < h; j++) for (int i = 0; i < w; i++) {
                Color p = A.GetPixel(x + i, y + j), q = B.GetPixel(x + i, y + j);
                sum += Math.Abs(p.R - q.R) + Math.Abs(p.G - q.G) + Math.Abs(p.B - q.B);
                n += 3;
            }
            return n == 0 ? 0 : sum / n;
        }
    }
    public static string LumaStats(string path, int x, int y, int w, int h) {
        using (var bmp = new Bitmap(path)) {
            double sum = 0; int dark = 0; long n = 0;
            for (int j = 0; j < h; j++) for (int i = 0; i < w; i++) {
                Color p = bmp.GetPixel(x + i, y + j);
                double l = 0.2126 * p.R + 0.7152 * p.G + 0.0722 * p.B;
                sum += l; n++;
                if (l < 110) dark++;
            }
            return string.Format("luma={0:F1} dark={1:F1}%", sum / n, 100.0 * dark / n);
        }
    }
    public static string BlendResidual(string p0, string p65, string p100, int x, int y, int w, int h) {
        using (var A = new Bitmap(p0))
        using (var B = new Bitmap(p65))
        using (var C = new Bitmap(p100)) {
            double sum = 0; double mx = 0; long n = 0;
            for (int j = 0; j < h; j++) for (int i = 0; i < w; i++) {
                Color a = A.GetPixel(x + i, y + j);
                Color b = B.GetPixel(x + i, y + j);
                Color c = C.GetPixel(x + i, y + j);
                double[] exp = {
                    0.65 * c.R + 0.35 * a.R,
                    0.65 * c.G + 0.35 * a.G,
                    0.65 * c.B + 0.35 * a.B
                };
                double[] got = { b.R, b.G, b.B };
                for (int k = 0; k < 3; k++) {
                    double d = Math.Abs(got[k] - exp[k]);
                    sum += d; n++;
                    if (d > mx) mx = d;
                }
            }
            return string.Format("mean={0:F2} max={1:F1}", sum / n, mx);
        }
    }
}
"@ -ReferencedAssemblies System.Drawing

[void][JmApply]::SetProcessDpiAwarenessContext([IntPtr](-4))

$outDir = Join-Path $env:TEMP "jm-apply-qa"
New-Item -ItemType Directory -Path $outDir -Force | Out-Null
$cfgPath = Join-Path $env:APPDATA "JustMute\config.json"
$logPath = Join-Path $env:APPDATA "JustMute\justmute.log"
$script:fail = 0

function Check([string]$Name, [bool]$Ok, [string]$Detail = "") {
    if ($Ok) { Write-Output ("PASS  {0} {1}" -f $Name, $Detail) }
    else { $script:fail++; Write-Output ("FAIL  {0} {1}" -f $Name, $Detail) }
}
function Get-JmPid {
    $p = @(Get-Process JustMute -ErrorAction SilentlyContinue) | Select-Object -First 1
    if (-not $p) { return $null }
    return [uint32]$p.Id
}
function Read-Cfg {
    return Get-Content -LiteralPath $cfgPath -Raw -Encoding UTF8 | ConvertFrom-Json
}
function Raw-Cfg {
    return Get-Content -LiteralPath $cfgPath -Raw -Encoding UTF8
}
function New-LogLines([int]$since) {
    if (-not (Test-Path -LiteralPath $logPath)) { return @() }
    $all = @(Get-Content -LiteralPath $logPath -Encoding UTF8)
    if ($since -ge $all.Count) { return @() }
    return @($all[$since..($all.Count - 1)])
}

$pidNow = Get-JmPid
if (-not $pidNow) {
    Start-Process -FilePath $Exe | Out-Null
    Start-Sleep -Milliseconds 1700
    $pidNow = Get-JmPid
}
if (-not $pidNow) { throw "JustMute is not running" }
$settings = [JmApply]::FindWindow($pidNow, "SettingsWindow", $true)
if ($settings -eq [IntPtr]::Zero) {
    & $Exe | Out-Null
    Start-Sleep -Milliseconds 1000
    $settings = [JmApply]::FindWindow($pidNow, "SettingsWindow", $true)
}
if ($settings -eq [IntPtr]::Zero) { throw "JustMute settings window not found" }
$overlay = [JmApply]::FindWindow($pidNow, "OverlayWindow", $true)
if ($overlay -eq [IntPtr]::Zero) { throw "JustMute overlay window not found" }

$opacity = [JmApply]::GetDlgItem($settings, 108)
$radius = [JmApply]::GetDlgItem($settings, 114)
$applyBtn = [JmApply]::GetDlgItem($settings, 116)
$saveBtn = [JmApply]::GetDlgItem($settings, 1)
$cancelBtn = [JmApply]::GetDlgItem($settings, 2)
if ($opacity -eq [IntPtr]::Zero -or $applyBtn -eq [IntPtr]::Zero) {
    throw "Opacity slider (108) or Apply button (116) missing - old build?"
}

$r = [JmApply]::Rect($overlay)
$ox = $r.Left; $oy = $r.Top; $ow = $r.Right - $r.Left; $oh = $r.Bottom - $r.Top
$hitX = $ox + [int]($ow / 2); $hitY = $oy + [int]($oh / 2)
$sampleX = 70; $sampleY = 22; $sampleW = 135; $sampleH = 34
Write-Output ("=== apply/opacity QA: pid={0} settings=0x{1:X} overlay=({2},{3}) {4}x{5} ===" -f $pidNow, $settings.ToInt64(), $ox, $oy, $ow, $oh)

$cfgBefore = Read-Cfg
$rawBefore = Raw-Cfg
$logStart = @(Get-Content -LiteralPath $logPath -Encoding UTF8).Count
$baseOpacity = [int]$cfgBefore.overlay_opacity
$baseRadius = if ($null -eq $cfgBefore.overlay_corner_radius) { 22 } else { [int]$cfgBefore.overlay_corner_radius }
if ($cfgBefore.overlay_theme -ne "midnight") { $baseRadius = 12 }
$applyLabel = -join ([char]0x5E94, [char]0x7528)  # "Apply" in Chinese
$stopPhrase = -join ([char[]](0x58F0,0x91CF,0x91C7,0x6837,0x5DF2,0x505C,0x6B62))  # level sampling stopped
$startPhrase = -join ([char[]](0x58F0,0x91CF,0x91C7,0x6837,0x5DF2,0x542F,0x52A8)) # level sampling started

Write-Output ("initial config: opacity={0} radius={1} theme={2} clickthrough={3} enabled={4}" -f $cfgBefore.overlay_opacity, $cfgBefore.overlay_corner_radius, $cfgBefore.overlay_theme, $cfgBefore.overlay_click_through, $cfgBefore.overlay_enabled)
Check "apply button label" ([JmApply]::Text($applyBtn) -eq $applyLabel) ("text=[{0}]" -f [JmApply]::Text($applyBtn))
Check "opacity slider range" (([JmApply]::SliderMin($opacity) -eq 0) -and ([JmApply]::SliderMax($opacity) -eq 100)) ("{0}..{1}" -f [JmApply]::SliderMin($opacity), [JmApply]::SliderMax($opacity))
Check "opacity slider reflects config" ([JmApply]::SliderPos($opacity) -eq $baseOpacity) ("slider={0} config={1}" -f [JmApply]::SliderPos($opacity), $baseOpacity)
if ($baseOpacity -le 0) { throw "Initial opacity is 0; raise it in Settings first so the click-through baseline can be exercised." }
if ($cfgBefore.overlay_click_through) { throw "Initial click-through is on; turn it off in Settings for this QA pass." }
if (-not $cfgBefore.overlay_enabled) { throw "Overlay is hidden; enable it before running this QA pass." }

[void][JmApply]::CaptureScreen($ox, $oy, $ow, $oh, (Join-Path $outDir "01-baseline-op65.png"))
[void][JmApply]::CaptureWindow($overlay, (Join-Path $outDir "01-overlay-op65.png"))
[void][JmApply]::CaptureWindow($settings, (Join-Path $outDir "01-settings-baseline.png"))
Check "baseline hit-test is client" ([JmApply]::HitTest($overlay, $hitX, $hitY) -eq 1) ("nchittest={0}" -f [JmApply]::HitTest($overlay, $hitX, $hitY))

Write-Output ""
Write-Output "=== draft only: slider 35% + radius 7 DIP, before Apply ==="
[JmApply]::SliderSet($opacity, 35)
[JmApply]::NotifyScroll($settings, $opacity)
[JmApply]::SliderSet($radius, 7)
[JmApply]::NotifyScroll($settings, $radius)
Start-Sleep -Milliseconds 350
[void][JmApply]::CaptureWindow($settings, (Join-Path $outDir "02-draft-op35-r7-settings.png"))
[void][JmApply]::CaptureScreen($ox, $oy, $ow, $oh, (Join-Path $outDir "02-draft-op35-r7-screen.png"))
Check "draft does not change config" ((Raw-Cfg) -eq $rawBefore)
Check "draft labels reflect sliders" (([JmApply]::SliderPos($opacity) -eq 35) -and ([JmApply]::SliderPos($radius) -eq 7))
$draftDiff = [JmApply]::MeanAbsDiff((Join-Path $outDir "01-baseline-op65.png"), (Join-Path $outDir "02-draft-op35-r7-screen.png"), 0, 0, $ow, $oh)
Check "draft not yet visible on overlay" ($draftDiff -lt 0.01) ("screen mean abs diff={0:F3}" -f $draftDiff)

Write-Output ""
Write-Output "=== Apply: opacity 35% + radius 7 DIP, window must stay open ==="
[JmApply]::Click($applyBtn)
Start-Sleep -Milliseconds 750
$settingsOpen = [JmApply]::IsWindow($settings) -and [JmApply]::IsWindowVisible($settings)
Check "settings stays open after Apply" $settingsOpen
$cfg = Read-Cfg
Check "Apply updates opacity" ([int]$cfg.overlay_opacity -eq 35) ("config={0}" -f $cfg.overlay_opacity)
Check "Apply updates radius" ([int]$cfg.overlay_corner_radius -eq 7) ("config={0}" -f $cfg.overlay_corner_radius)
$newLines = New-LogLines $logStart
$savedLine = @($newLines | Where-Object { $_ -match 'opacity=35' -and $_ -match 'corner_radius=7' })
Check "Apply logs persisted settings" ($savedLine.Count -ge 1)
[void][JmApply]::CaptureScreen($ox, $oy, $ow, $oh, (Join-Path $outDir "03-applied-op35-r7.png"))
[void][JmApply]::CaptureWindow($overlay, (Join-Path $outDir "03-overlay-op35-r7.png"))
[void][JmApply]::CaptureWindow($settings, (Join-Path $outDir "03-applied-op35-r7-settings.png"))
$applyDiff = [JmApply]::MeanAbsDiff((Join-Path $outDir "01-baseline-op65.png"), (Join-Path $outDir "03-applied-op35-r7.png"), 0, 0, $ow, $oh)
Check "Apply immediately changes live overlay" ($applyDiff -gt 1.0) ("screen mean abs diff={0:F2}" -f $applyDiff)
Check "hit-test still interactive at 35%" ([JmApply]::HitTest($overlay, $hitX, $hitY) -eq 1) ("nchittest={0}" -f [JmApply]::HitTest($overlay, $hitX, $hitY))
$ex = [JmApply]::ExStyle($overlay)
Check "click-through preference untouched by Apply" (($ex -band 0x20) -eq 0) ("exstyle=0x{0:X}" -f $ex)

Write-Output ""
Write-Output "=== opacity 0%: fully transparent + automatic mouse pass-through ==="
[JmApply]::SliderSet($opacity, 0)
[JmApply]::NotifyScroll($settings, $opacity)
Start-Sleep -Milliseconds 300
[void][JmApply]::CaptureWindow($settings, (Join-Path $outDir "04-draft-op0-settings.png"))
$cfg = Read-Cfg
Check "0% draft not applied before Apply" ([int]$cfg.overlay_opacity -eq 35) ("config still {0}" -f $cfg.overlay_opacity)
Check "0% label reaches slider minimum" ([JmApply]::SliderPos($opacity) -eq 0)
[JmApply]::Click($applyBtn)
Start-Sleep -Milliseconds 750
Check "settings stays open after Apply at 0%" ([JmApply]::IsWindowVisible($settings))
$cfg = Read-Cfg
Check "0% opacity is persisted" ([int]$cfg.overlay_opacity -eq 0) ("config={0}" -f $cfg.overlay_opacity)
$newLines = New-LogLines $logStart
Check "0% Apply logs opacity=0" (@($newLines | Where-Object { $_ -match 'opacity=0' }).Count -ge 1)
Check "0% Apply stops level timer and releases stream" (@($newLines | Where-Object { $_ -match $stopPhrase }).Count -ge 1)
Check "overlay window still exists at 0%" ([JmApply]::IsWindow($overlay))
Check "overlay window still visible-flagged at 0%" ([JmApply]::IsWindowVisible($overlay))
[void][JmApply]::CaptureScreen($ox, $oy, $ow, $oh, (Join-Path $outDir "05-applied-op0.png"))
Start-Sleep -Milliseconds 250
[void][JmApply]::CaptureScreen($ox, $oy, $ow, $oh, (Join-Path $outDir "05-applied-op0-repeat.png"))
[void][JmApply]::CaptureWindow($settings, (Join-Path $outDir "05-applied-op0-settings.png"))
$repeatDiff = [JmApply]::MeanAbsDiff((Join-Path $outDir "05-applied-op0.png"), (Join-Path $outDir "05-applied-op0-repeat.png"), 0, 0, $ow, $oh)
Check "0% capture contains no fading badge residue" ($repeatDiff -lt 0.01) ("repeat diff={0:F3}" -f $repeatDiff)
$zeroStats = [JmApply]::LumaStats((Join-Path $outDir "05-applied-op0.png"), $sampleX, $sampleY, $sampleW, $sampleH)
$baseStats = [JmApply]::LumaStats((Join-Path $outDir "01-baseline-op65.png"), $sampleX, $sampleY, $sampleW, $sampleH)
Check "0% interior is the background, not the badge" ($zeroStats -match 'luma=[2-9]\d\d\.' -or $zeroStats -match 'luma=1\d\d\.') ("0% {0}; baseline {1}" -f $zeroStats, $baseStats)
$hitZero = [JmApply]::HitTest($overlay, $hitX, $hitY)
Check "0% passes mouse hit-test through (HTTRANSPARENT=-1)" ($hitZero -eq -1) ("nchittest={0}" -f $hitZero)
Check "WS_EX_TRANSPARENT preference not mutated at 0%" (([JmApply]::ExStyle($overlay) -band 0x20) -eq 0) ("exstyle=0x{0:X}" -f [JmApply]::ExStyle($overlay))

Write-Output ""
Write-Output "=== 100%: fully opaque ==="
[JmApply]::SliderSet($opacity, 100)
[JmApply]::NotifyScroll($settings, $opacity)
Start-Sleep -Milliseconds 250
[JmApply]::Click($applyBtn)
Start-Sleep -Milliseconds 750
$cfg = Read-Cfg
Check "100% opacity is persisted" ([int]$cfg.overlay_opacity -eq 100) ("config={0}" -f $cfg.overlay_opacity)
Check "settings stays open after 100% Apply" ([JmApply]::IsWindowVisible($settings))
[void][JmApply]::CaptureScreen($ox, $oy, $ow, $oh, (Join-Path $outDir "06-applied-op100.png"))
[void][JmApply]::CaptureWindow($overlay, (Join-Path $outDir "06-overlay-op100.png"))
Check "hit-test interactive at 100%" ([JmApply]::HitTest($overlay, $hitX, $hitY) -eq 1)
$newLines = New-LogLines $logStart
Check "100% Apply restarts level timer" (@($newLines | Where-Object { $_ -match $startPhrase }).Count -ge 1)
$hundredStats = [JmApply]::LumaStats((Join-Path $outDir "06-applied-op100.png"), $sampleX, $sampleY, $sampleW, $sampleH)
Check "100% interior is the opaque badge" ($hundredStats -match 'luma=[0-9]\d\.' -or $hundredStats -match 'luma=1[01]\d\.') ("100% {0}" -f $hundredStats)

Write-Output ""
Write-Output "=== restore original opacity/radius via Apply, then verify op-65 compositing ==="
[JmApply]::SliderSet($opacity, $baseOpacity)
[JmApply]::NotifyScroll($settings, $opacity)
[JmApply]::SliderSet($radius, $baseRadius)
[JmApply]::NotifyScroll($settings, $radius)
Start-Sleep -Milliseconds 250
[JmApply]::Click($applyBtn)
Start-Sleep -Milliseconds 750
$cfg = Read-Cfg
Check "restored opacity" ([int]$cfg.overlay_opacity -eq $baseOpacity) ("config={0}" -f $cfg.overlay_opacity)
Check "restored radius" ([int]$cfg.overlay_corner_radius -eq $baseRadius) ("config={0}" -f $cfg.overlay_corner_radius)
Check "settings still open after restore Apply" ([JmApply]::IsWindowVisible($settings))
[void][JmApply]::CaptureScreen($ox, $oy, $ow, $oh, (Join-Path $outDir "07-applied-restored.png"))
[void][JmApply]::CaptureWindow($overlay, (Join-Path $outDir "07-overlay-restored.png"))
Check "hit-test interactive after restoring opacity" ([JmApply]::HitTest($overlay, $hitX, $hitY) -eq 1) ("nchittest={0}" -f [JmApply]::HitTest($overlay, $hitX, $hitY))
$blend = [JmApply]::BlendResidual((Join-Path $outDir "05-applied-op0.png"), (Join-Path $outDir "07-applied-restored.png"), (Join-Path $outDir "06-applied-op100.png"), $sampleX, $sampleY, $sampleW, $sampleH)
$blendMean = [double]([regex]::Match($blend, 'mean=([0-9.]+)').Groups[1].Value)
Check "65% capture matches 65% blend of 0% and 100% frames" ($blendMean -lt 2.5) ("mean abs residual={0}" -f $blend)

Write-Output ""
Write-Output "=== Cancel discards un-applied edits; Save still closes and persists ==="
$cfgSnapshot = Read-Cfg | ConvertTo-Json -Compress
[JmApply]::SliderSet($opacity, 80)
[JmApply]::NotifyScroll($settings, $opacity)
Start-Sleep -Milliseconds 200
Check "un-applied 80% draft leaves config alone" ((Read-Cfg | ConvertTo-Json -Compress) -eq $cfgSnapshot)
[JmApply]::Click($cancelBtn)
Start-Sleep -Milliseconds 600
Check "Cancel closes the settings window" (-not [JmApply]::IsWindow($settings))
Check "Cancel keeps the last applied config (not 80%)" ([int](Read-Cfg).overlay_opacity -eq $baseOpacity) ("config={0}" -f (Read-Cfg).overlay_opacity)

& $Exe | Out-Null
Start-Sleep -Milliseconds 1000
$settings = [JmApply]::FindWindow($pidNow, "SettingsWindow", $true)
if ($settings -eq [IntPtr]::Zero) { throw "Could not reopen settings for final Save check" }
$opacity = [JmApply]::GetDlgItem($settings, 108)
$saveBtn = [JmApply]::GetDlgItem($settings, 1)
Check "reopened slider reflects persisted opacity" ([JmApply]::SliderPos($opacity) -eq $baseOpacity) ("slider={0}" -f [JmApply]::SliderPos($opacity))
[JmApply]::Click($saveBtn)
Start-Sleep -Milliseconds 700
Check "Save and Apply still closes the settings window" (-not [JmApply]::IsWindow($settings))
$cfg = Read-Cfg
Check "Save and Apply keeps restored values" (([int]$cfg.overlay_opacity -eq $baseOpacity) -and ([int]$cfg.overlay_corner_radius -eq $baseRadius))
& $Exe | Out-Null
Start-Sleep -Milliseconds 1000
$settings2 = [JmApply]::FindWindow($pidNow, "SettingsWindow", $true)
Check "settings can be reopened and stays open for inspection" ($settings2 -ne [IntPtr]::Zero)

Write-Output ""
Write-Output ("QA artifacts: {0}" -f $outDir)
if ($script:fail -gt 0) {
    Write-Output ("RESULT: {0} FAILURES" -f $script:fail)
    exit 1
}
Write-Output "RESULT: ALL PASS"
