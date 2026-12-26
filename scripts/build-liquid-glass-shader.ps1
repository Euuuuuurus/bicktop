$ErrorActionPreference = 'Stop'
$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$hlsl = Join-Path $repoRoot 'crates\bicktop\src\gfx\liquid_glass_effect.hlsl'
$assets = Join-Path $repoRoot 'crates\bicktop\assets'
$pixelOutput = Join-Path $assets 'liquid_glass_effect.cso'
$vertexOutput = Join-Path $assets 'liquid_glass_vertex.cso'

$kitRoot = 'C:\Program Files (x86)\Windows Kits\10'
$fxc = Get-ChildItem (Join-Path $kitRoot 'bin') -Directory |
    Sort-Object Name -Descending |
    ForEach-Object { Join-Path $_.FullName 'x64\fxc.exe' } |
    Where-Object { Test-Path -LiteralPath $_ } |
    Select-Object -First 1
if (-not $fxc) {
    throw 'Windows SDK fxc.exe was not found.'
}

New-Item -ItemType Directory -Path $assets -Force | Out-Null
& $fxc /T ps_5_0 /E ps /O3 /Fo $pixelOutput /nologo $hlsl
if ($LASTEXITCODE -ne 0) {
    throw "Liquid-glass ps_5_0 compilation failed with exit code $LASTEXITCODE."
}
& $fxc /T vs_5_0 /E vs /O3 /Fo $vertexOutput /nologo $hlsl
if ($LASTEXITCODE -ne 0) {
    throw "Liquid-glass vs_5_0 compilation failed with exit code $LASTEXITCODE."
}

Write-Host "Built D3D11 shaders: $pixelOutput and $vertexOutput"
