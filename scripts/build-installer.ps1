$ErrorActionPreference = 'Stop'
$env:PATH = "C:\Users\2j\.cargo\bin;$env:PATH"

$root = Split-Path -Parent $PSScriptRoot
Push-Location $root
try {
    # Stop running Bicktop instance so target\release\bicktop.exe can be updated.
    Get-Process -Name bicktop -ErrorAction SilentlyContinue | Stop-Process -Force

    Write-Host "[1/2] Building release bicktop.exe ..."
    cargo build --release -p bicktop
    if ($LASTEXITCODE -ne 0) { throw "bicktop release build failed" }

    $bicktopExe = Join-Path $root "target\release\bicktop.exe"
    if (-not (Test-Path $bicktopExe)) { throw "Missing $bicktopExe" }

    Write-Host "[2/2] Building embedded installer bicktop-setup.exe ..."
    $env:BICKTOP_EMBED_EXE = $bicktopExe
    try {
        cargo build --release -p bicktop-installer
        if ($LASTEXITCODE -ne 0) { throw "bicktop-installer release build failed" }
    } finally {
        Remove-Item Env:BICKTOP_EMBED_EXE -ErrorAction SilentlyContinue
    }

    $distDir = Join-Path $root "dist"
    New-Item -ItemType Directory -Force -Path $distDir | Out-Null
    $setupSrc = Join-Path $root "target\release\bicktop-setup.exe"
    $setupDst = Join-Path $distDir "bicktop-setup.exe"
    Copy-Item -Force $setupSrc $setupDst

    $exeSize = (Get-Item $bicktopExe).Length
    $setupSize = (Get-Item $setupDst).Length
    Write-Host ("Built {0} ({1:N0} bytes)" -f $bicktopExe, $exeSize)
    Write-Host ("Built {0} ({1:N0} bytes)" -f $setupDst, $setupSize)
    if ($setupSize -le $exeSize) {
        throw "Installer payload check failed: bicktop-setup.exe ($setupSize) is not larger than bicktop.exe ($exeSize)"
    }
} finally {
    Pop-Location
}
