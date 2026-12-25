param(
    [string]$Prefix = "capture",
    [string]$OutDir = "$PSScriptRoot"
)

# Dev-only helper: capture JustMute's own windows with PrintWindow at physical DPI.
$ErrorActionPreference = "Stop"
Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class JmDpi {
    [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr v);
}
"@
[void][JmDpi]::SetProcessDpiAwarenessContext([IntPtr](-4))
Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class JmCap {
    public delegate bool EnumProc(IntPtr h, IntPtr p);
    [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc cb, IntPtr p);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder sb, int n);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetClassNameW(IntPtr h, StringBuilder sb, int n);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] static extern IntPtr GetWindowLongPtr(IntPtr h, int idx);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] static extern bool PrintWindow(IntPtr h, IntPtr hdc, uint flags);
    public struct RECT { public int Left, Top, Right, Bottom; }
    public static IntPtr Find(uint pid, string classPart) {
        IntPtr found = IntPtr.Zero;
        EnumWindows((h, p) => {
            uint q; GetWindowThreadProcessId(h, out q);
            if (q == pid && IsWindowVisible(h)) {
                var sb = new StringBuilder(512); GetClassNameW(h, sb, 512);
                if (sb.ToString().Contains(classPart)) { found = h; return false; }
            }
            return true;
        }, IntPtr.Zero);
        return found;
    }
    public static string Describe(IntPtr h) {
        var sb = new StringBuilder(512); GetWindowText(h, sb, 512);
        RECT r; GetWindowRect(h, out r);
        return string.Format("hwnd=0x{0:X} title=[{1}] ex=0x{2:X} rect=({3},{4})-({5},{6}) size={7}x{8}",
            h.ToInt64(), sb.ToString(), GetWindowLongPtr(h, -20).ToInt64(),
            r.Left, r.Top, r.Right, r.Bottom, r.Right - r.Left, r.Bottom - r.Top);
    }
    public static bool Capture(IntPtr h, string path) {
        RECT r; GetWindowRect(h, out r);
        int w = r.Right - r.Left, hh = r.Bottom - r.Top;
        using (var bmp = new System.Drawing.Bitmap(w, hh)) {
            using (var g = System.Drawing.Graphics.FromImage(bmp)) {
                IntPtr dc = g.GetHdc();
                bool ok = PrintWindow(h, dc, 2);
                g.ReleaseHdc(dc);
                if (!ok) { ok = PrintWindow(h, dc, 0); }
                bmp.Save(path, System.Drawing.Imaging.ImageFormat.Png);
                return ok;
            }
        }
    }
}
"@ -ReferencedAssemblies System.Drawing

New-Item -ItemType Directory -Path $OutDir -Force | Out-Null
$procs = @(Get-Process justmute -ErrorAction SilentlyContinue) + @(Get-Process justmute-temp -ErrorAction SilentlyContinue)
if ($procs.Count -eq 0) { throw "No JustMute process is running." }
$p = $procs[0]
Write-Output "process=$($p.ProcessName) pid=$($p.Id)"
$targets = @(
    @{ Part = "SettingsWindow"; File = "$Prefix-settings.png" },
    @{ Part = "OverlayWindow"; File = "$Prefix-overlay.png" }
)
foreach ($t in $targets) {
    $h = [JmCap]::Find([uint32]$p.Id, $t.Part)
    if ($h -eq [IntPtr]::Zero) { Write-Output "not found: $($t.Part)"; continue }
    Write-Output ([JmCap]::Describe($h))
    $path = Join-Path $OutDir $t.File
    Write-Output "capture $($t.File) -> $([JmCap]::Capture($h, $path))"
}
