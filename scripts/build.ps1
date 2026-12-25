[CmdletBinding()]
param(
    [switch]$SkipTests,
    [switch]$Install
)

# Build, test, and package JustMute.
$ErrorActionPreference = "Continue"
$root = Split-Path -Parent $PSScriptRoot
Push-Location $root
try {
    if (-not $SkipTests) {
        Write-Host "== cargo test =="
        & cargo test 2>&1 | ForEach-Object { Write-Host $_ }
        if ($LASTEXITCODE -ne 0) { throw "cargo test failed with exit code $LASTEXITCODE" }
    }

    Write-Host "== cargo build --release =="
    & cargo build --release 2>&1 | ForEach-Object { Write-Host $_ }
    if ($LASTEXITCODE -ne 0) { throw "cargo build --release failed with exit code $LASTEXITCODE" }

    $dist = Join-Path $root "dist"
    New-Item -ItemType Directory -Path $dist -Force | Out-Null
    Copy-Item (Join-Path $root "target\release\justmute.exe") (Join-Path $dist "JustMute.exe") -Force

    # In some sandboxed workspaces, every file under the workspace inherits a
    # Low mandatory integrity label. Windows then starts the exe at Low
    # integrity even from an elevated shell, which blocks tray-icon registration
    # against an elevated taskbar. If a Low label is present on this machine,
    # lift it to High for the build outputs. (No-op on normal machines.)
    function Repair-LowIntegrityLabel([string]$Path) {
        if (-not (Test-Path -LiteralPath $Path)) { return }
        $aclText = (& icacls $Path 2>&1 | Out-String)
        if ($aclText -notmatch 'Low Mandatory Level') { return }
        & icacls $Path /setintegritylevel High 2>&1 | Out-Null
        $check = (& icacls $Path 2>&1 | Out-String)
        if ($check -notmatch 'Low Mandatory Level' -and $check -match 'High Mandatory Level') {
            Write-Host "Raised integrity label to High: $Path"
        }
        else {
            Write-Warning "Could not raise the Low integrity label on $Path. Run this script from an elevated PowerShell, or launch the installed copy under %LOCALAPPDATA%\Programs\JustMute instead."
        }
    }
    Repair-LowIntegrityLabel (Join-Path $root "target\release\justmute.exe")
    Repair-LowIntegrityLabel (Join-Path $dist "JustMute.exe")

    if ($Install) {
        $installDir = Join-Path $env:LOCALAPPDATA "Programs\JustMute"
        try {
            New-Item -ItemType Directory -Path $installDir -Force | Out-Null
            Copy-Item (Join-Path $dist "JustMute.exe") (Join-Path $installDir "JustMute.exe") -Force -ErrorAction Stop
            Copy-Item (Join-Path $root "README.md") (Join-Path $installDir "README.md") -Force
            Copy-Item (Join-Path $root "LICENSE") (Join-Path $installDir "LICENSE") -Force
            Write-Host "Installed: $(Join-Path $installDir 'JustMute.exe')"
        }
        catch {
            Write-Warning "Could not update $installDir. Exit any running JustMute instance and retry -Install. ($($_.Exception.Message))"
        }
    }

    $versionLine = Select-String -Path (Join-Path $root "Cargo.toml") -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1
    $version = if ($versionLine) { $versionLine.Matches[0].Groups[1].Value } else { "dev" }
    $zip = Join-Path $dist "JustMute-v$version-win-x64.zip"
    if (Test-Path $zip) { Remove-Item $zip -Force }
    $items = @(
        (Join-Path $dist "JustMute.exe"),
        (Join-Path $root "README.md"),
        (Join-Path $root "LICENSE"),
        (Join-Path $root "docs")
    )
    Compress-Archive -Path $items -DestinationPath $zip -CompressionLevel Optimal

    $exe = Get-Item (Join-Path $dist "JustMute.exe")
    $archive = Get-Item $zip
    Write-Host ""
    Write-Host ("Built {0} ({1:N0} bytes)" -f $exe.FullName, $exe.Length)
    Write-Host ("Built {0} ({1:N0} bytes)" -f $archive.FullName, $archive.Length)
}
finally {
    Pop-Location
}
