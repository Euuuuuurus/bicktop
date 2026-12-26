param([switch]$SkipBuild)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName PresentationCore
$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$artifactDir = Join-Path $repoRoot 'artifacts\motion'
$buildTarget = Join-Path $repoRoot 'target\motion-gate'
$traceDir = Join-Path $artifactDir 'frame-trace'
$fadeTraceDir = Join-Path $artifactDir 'frame-trace-fade'
$scaleTraceDir = Join-Path $artifactDir 'frame-trace-scale'
$reducedTraceDir = Join-Path $artifactDir 'frame-trace-reduced'
New-Item -ItemType Directory -Path $artifactDir -Force | Out-Null

function Assert-True([bool]$Condition, [string]$Message) {
    if (-not $Condition) { throw "ASSERT FAILED: $Message" }
}

function Reset-Directory([string]$Path) {
    $full = [IO.Path]::GetFullPath($Path)
    $root = [IO.Path]::GetFullPath($artifactDir) + [IO.Path]::DirectorySeparatorChar
    if (-not $full.StartsWith($root, [StringComparison]::OrdinalIgnoreCase)) {
        throw "refusing to reset path outside motion artifacts: $full"
    }
    if (Test-Path -LiteralPath $full) { Remove-Item -LiteralPath $full -Recurse -Force }
    New-Item -ItemType Directory -Path $full -Force | Out-Null
}

if (-not $SkipBuild) {
    $env:PATH = 'C:\Users\2j\.cargo\bin;' + $env:PATH
    & cargo build --release -p bicktop --target-dir $buildTarget --quiet
    if ($LASTEXITCODE -ne 0) { throw 'release build failed' }
}
$exe = if ($env:BICKTOP_MOTION_EXE) {
    $env:BICKTOP_MOTION_EXE
} else {
    Join-Path $buildTarget 'release\bicktop.exe'
}
Assert-True (Test-Path -LiteralPath $exe) 'release executable missing'
$settingsPng = Join-Path $artifactDir 'settings-general.png'
$render = Start-Process -FilePath $exe -ArgumentList @(
    '--render-settings-png', $settingsPng, '--page', 'general', '--size', '1280x900', '--scale', '1.0'
) -WindowStyle Hidden -Wait -PassThru
Assert-True ($render.ExitCode -eq 0 -and (Test-Path -LiteralPath $settingsPng)) 'settings motion controls did not render'

$nativeSource = @'
using System;
using System.Runtime.InteropServices;
using System.Text;

public static class BicktopMotionNative {
    public delegate bool EnumProc(IntPtr hwnd, IntPtr lparam);
    [DllImport("user32.dll")] public static extern bool SetThreadDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc callback, IntPtr lparam);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetClassName(IntPtr hwnd, StringBuilder value, int capacity);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowText(IntPtr hwnd, StringBuilder value, int capacity);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern IntPtr SendMessage(IntPtr hwnd, uint message, IntPtr wparam, IntPtr lparam);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr hwnd, uint message, IntPtr wparam, IntPtr lparam);

    public static IntPtr FindMain(uint wantedPid) {
        IntPtr found = IntPtr.Zero;
        EnumWindows((hwnd, _) => {
            uint pid; GetWindowThreadProcessId(hwnd, out pid);
            if (pid != wantedPid) return true;
            var name = new StringBuilder(128); GetClassName(hwnd, name, name.Capacity);
            if (name.ToString() == "Bicktop.NativeShell") { found = hwnd; return false; }
            return true;
        }, IntPtr.Zero);
        return found;
    }

    public static string Title(IntPtr hwnd) {
        var value = new StringBuilder(4096); GetWindowText(hwnd, value, value.Capacity); return value.ToString();
    }
}
'@
Add-Type -TypeDefinition $nativeSource
[BicktopMotionNative]::SetThreadDpiAwarenessContext([IntPtr](-4)) | Out-Null

function Wait-Until([scriptblock]$Probe, [int]$TimeoutMs, [string]$Message) {
    $deadline = [DateTime]::UtcNow.AddMilliseconds($TimeoutMs)
    do {
        $value = & $Probe
        if ($value -is [IntPtr] -and $value -ne [IntPtr]::Zero) { return $value }
        if ($value -is [bool] -and $value) { return $true }
        if ($null -ne $value -and $value -isnot [bool] -and $value -isnot [IntPtr]) { return $value }
        Start-Sleep -Milliseconds 8
    } while ([DateTime]::UtcNow -lt $deadline)
    throw "TIMEOUT: $Message"
}

function Start-MotionRun([string]$Name, [int]$Schema, [bool]$ReduceMotion, [string]$Animation, [string]$Frames) {
    Reset-Directory $Frames
    $runRoot = Join-Path ([IO.Path]::GetTempPath()) ('Bicktop.Motion.' + $Name + '.' + [guid]::NewGuid().ToString('N'))
    $appData = Join-Path $runRoot 'LocalAppData'
    $dataDir = Join-Path $appData 'Bicktop'
    New-Item -ItemType Directory -Path $dataDir -Force | Out-Null
    $settings = @{
        schema_version = $Schema
        animation_speed = 1.0
        reduce_motion = $ReduceMotion
        run_mode = 'start'
        start_animation = $Animation
        start_hotkey = 'ctrl-shift-space'
        start_win_key_enabled = $false
        start_fullscreen = $false
    }
    $board = @{
        schema_version = 2
        groups = @(@{ id = 'desktop'; title = 'Desktop'; collapsed = $false })
        tiles = @(@{ id = 'motion-target'; kind = 'app'; target = 'C:\Bicktop\MotionTarget.exe'; title_override = 'Motion Target'; size = 'large'; group = 'desktop'; color_override = $null; live_enabled = $false; last_opened_unix_ms = $null })
    }
    [IO.File]::WriteAllText((Join-Path $dataDir 'settings.json'), ($settings | ConvertTo-Json -Depth 8 -Compress), [Text.UTF8Encoding]::new($false))
    [IO.File]::WriteAllText((Join-Path $dataDir 'tiles.json'), ($board | ConvertTo-Json -Depth 12 -Compress), [Text.UTF8Encoding]::new($false))
    $info = [Diagnostics.ProcessStartInfo]::new()
    $info.FileName = $exe
    $info.ArgumentList.Add('--windowed')
    $info.UseShellExecute = $false
    $info.EnvironmentVariables['LOCALAPPDATA'] = $appData
    $info.EnvironmentVariables['BICKTOP_POWER_DRYRUN'] = '1'
    $info.EnvironmentVariables['BICKTOP_OPEN_DRYRUN'] = '1'
    $info.EnvironmentVariables['BICKTOP_FRAME_TRACE_DIR'] = $Frames
    $info.EnvironmentVariables['BICKTOP_FRAME_TRACE_MAX'] = '96'
    $info.EnvironmentVariables['BICKTOP_SINGLETON_NAME'] = 'Local\Bicktop.Motion.' + [guid]::NewGuid().ToString('N')
    $info.EnvironmentVariables['BICKTOP_RUN_KEY_OVERRIDE'] = 'Software\Bicktop\Tests\Motion-' + [guid]::NewGuid().ToString('N')
    $info.EnvironmentVariables['BICKTOP_E2E_OBSERVE'] = '1'
    $process = [Diagnostics.Process]::Start($info)
    $main = Wait-Until { [BicktopMotionNative]::FindMain([uint32]$process.Id) } 8000 'main window'
    return [pscustomobject]@{ Process = $process; Main = $main; Root = $runRoot }
}

function Stop-MotionRun([object]$Run) {
    if ($null -eq $Run -or $Run.Process.HasExited) { return }
    [BicktopMotionNative]::SendMessage($Run.Main, 0x0010u, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
    if (-not $Run.Process.WaitForExit(3000)) { $Run.Process.Kill(); $Run.Process.WaitForExit() }
    if ($Run.Root -and (Test-Path -LiteralPath $Run.Root)) {
        Remove-Item -LiteralPath $Run.Root -Recurse -Force
    }
}

function Trigger-MotionInteractions([object]$Run, [bool]$Reduced) {
    # WM_APP + 4 opens the Start surface. The diagnostic title exposes the
    # real client-space tile center for pointer-driven hover and menu frames.
    [BicktopMotionNative]::PostMessage($Run.Main, 0x8004u, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
    $deadline = [DateTime]::UtcNow.AddMilliseconds(1600)
    do {
        $title = [BicktopMotionNative]::Title($Run.Main)
        if ($title -match 'tile_x=[0-9]+.*tile_y=[0-9]+') { break }
        Start-Sleep -Milliseconds 8
    } while ([DateTime]::UtcNow -lt $deadline)
    Start-Sleep -Milliseconds $(if ($Reduced) { 15 } else { 60 })
    if ($title -notmatch 'tile_x=([0-9]+).*tile_y=([0-9]+)') { throw "tile geometry missing from title: $title" }
    $x = [int]$Matches[1]; $y = [int]$Matches[2]
    $inside = [IntPtr](($y -shl 16) -bor ($x -band 0xffff))
    $outside = [IntPtr](32 -bor (32 -shl 16))
    [BicktopMotionNative]::PostMessage($Run.Main, 0x0200u, [IntPtr]::Zero, $inside) | Out-Null
    Start-Sleep -Milliseconds 170
    [BicktopMotionNative]::PostMessage($Run.Main, 0x0200u, [IntPtr]::Zero, $outside) | Out-Null
    Start-Sleep -Milliseconds 170
    [BicktopMotionNative]::PostMessage($Run.Main, 0x0205u, [IntPtr]::Zero, $inside) | Out-Null
    Start-Sleep -Milliseconds 190
    [BicktopMotionNative]::PostMessage($Run.Main, 0x0100u, [IntPtr]27, [IntPtr]::Zero) | Out-Null
    Start-Sleep -Milliseconds 160
    [BicktopMotionNative]::PostMessage($Run.Main, 0x0201u, [IntPtr]1, $inside) | Out-Null
    Start-Sleep -Milliseconds 30
    [BicktopMotionNative]::PostMessage($Run.Main, 0x0202u, [IntPtr]::Zero, $inside) | Out-Null
    Start-Sleep -Milliseconds 330
    $finalTitle = [BicktopMotionNative]::Title($Run.Main)
    if ($finalTitle -match 'start_visible=1') { throw 'tile launch did not collapse Start' }
}

function Read-Bitmap([string]$Path) {
    $stream = [IO.File]::OpenRead($Path)
    try {
        $frame = [Windows.Media.Imaging.BitmapFrame]::Create(
            $stream,
            [Windows.Media.Imaging.BitmapCreateOptions]::PreservePixelFormat,
            [Windows.Media.Imaging.BitmapCacheOption]::OnLoad
        )
        $stride = $frame.PixelWidth * 4
        $pixels = [byte[]]::new($stride * $frame.PixelHeight)
        $frame.CopyPixels($pixels, $stride, 0)
        return [pscustomobject]@{ Width = $frame.PixelWidth; Height = $frame.PixelHeight; Pixels = $pixels }
    } finally { $stream.Dispose() }
}

function Measure-Trace([string]$Directory) {
    $files = @(Get-ChildItem -LiteralPath $Directory -File -Filter 'frame-*.png' | Sort-Object Name)
    $previous = $null
    $steps = [Collections.Generic.List[object]]::new()
    foreach ($file in $files) {
        $current = Read-Bitmap $file.FullName
        if ($null -ne $previous) {
            if ($current.Width -ne $previous.Width -or $current.Height -ne $previous.Height) {
                $previous = [pscustomobject]@{ Name = $file.Name; Width = $current.Width; Height = $current.Height; Pixels = $current.Pixels }
                continue
            }
            $sampled = 0; $changed = 0; $energy = 0L
            for ($y = 0; $y -lt $current.Height; $y += 4) {
                $row = $y * $current.Width * 4
                for ($x = 0; $x -lt $current.Width; $x += 4) {
                    $offset = $row + $x * 4
                    $delta = [Math]::Abs([int]$current.Pixels[$offset] - [int]$previous.Pixels[$offset]) +
                        [Math]::Abs([int]$current.Pixels[$offset + 1] - [int]$previous.Pixels[$offset + 1]) +
                        [Math]::Abs([int]$current.Pixels[$offset + 2] - [int]$previous.Pixels[$offset + 2])
                    $sampled++
                    if ($delta -gt 12) { $changed++ }
                    $energy += $delta
                }
            }
            $steps.Add([pscustomobject]@{
                From = $previous.Name
                To = $file.Name
                ChangedSamples = $changed
                ChangedRatio = [Math]::Round($changed / [double]$sampled, 6)
                MeanDelta = [Math]::Round($energy / [double]($sampled * 3), 3)
            })
        }
        $previous = [pscustomobject]@{ Name = $file.Name; Width = $current.Width; Height = $current.Height; Pixels = $current.Pixels }
    }
    $animated = @($steps | Where-Object { $_.ChangedRatio -gt 0.0005 })
    return [pscustomobject]@{
        Frames = $files.Count
        ChangedAdjacentFrames = $animated.Count
        MaxChangedRatio = if ($animated.Count) { ($animated | Measure-Object ChangedRatio -Maximum).Maximum } else { 0.0 }
        Steps = $steps
    }
}

$motionRun = $null
$fadeRun = $null
$scaleRun = $null
$reducedRun = $null
try {
    # A hidden V3 reduce_motion=true is intentionally supplied. Schema migration
    # must make it animate without asking the user to repair settings by hand.
    $motionRun = Start-MotionRun 'migration' 3 $true 'slide' $traceDir
    Trigger-MotionInteractions $motionRun $false
    Stop-MotionRun $motionRun
    $motionRun = $null

    $fadeRun = Start-MotionRun 'fade' 4 $false 'fade' $fadeTraceDir
    Trigger-MotionInteractions $fadeRun $false
    Stop-MotionRun $fadeRun
    $fadeRun = $null

    $scaleRun = Start-MotionRun 'scale' 4 $false 'scale' $scaleTraceDir
    Trigger-MotionInteractions $scaleRun $false
    Stop-MotionRun $scaleRun
    $scaleRun = $null

    $reducedRun = Start-MotionRun 'reduced' 4 $true 'slide' $reducedTraceDir
    Trigger-MotionInteractions $reducedRun $true
    Stop-MotionRun $reducedRun
    $reducedRun = $null

    $motion = Measure-Trace $traceDir
    $fade = Measure-Trace $fadeTraceDir
    $scale = Measure-Trace $scaleTraceDir
    $reduced = Measure-Trace $reducedTraceDir
    Assert-True ($motion.Frames -ge 12) "real process emitted only $($motion.Frames) frames"
    Assert-True ($motion.ChangedAdjacentFrames -ge 12) "real pixels changed in only $($motion.ChangedAdjacentFrames) adjacent frames"
    Assert-True ($motion.MaxChangedRatio -gt 0.01) "largest rendered transition changed only $($motion.MaxChangedRatio) of pixels"
    Assert-True ($fade.ChangedAdjacentFrames -ge 12) "fade rendered in only $($fade.ChangedAdjacentFrames) changing frames"
    Assert-True ($scale.ChangedAdjacentFrames -ge 12) "scale rendered in only $($scale.ChangedAdjacentFrames) changing frames"
    Assert-True ($reduced.ChangedAdjacentFrames -lt $motion.ChangedAdjacentFrames) 'explicit V4 reduce-motion did not suppress intermediate frames'

    $report = [pscustomobject]@{
        GeneratedAtUtc = [DateTime]::UtcNow.ToString('o')
        MigrationPath = [pscustomobject]@{ Schema = 3; SavedReduceMotion = $true; Expected = 'animate after V4 migration' }
        Motion = $motion
        FadeMotion = $fade
        ScaleMotion = $scale
        ExplicitReducedMotion = $reduced
    }
    $reportPath = Join-Path $artifactDir 'REPORT.json'
    [IO.File]::WriteAllText($reportPath, ($report | ConvertTo-Json -Depth 8), [Text.UTF8Encoding]::new($false))
    Write-Host "motion ok: slide=$($motion.ChangedAdjacentFrames)/$($motion.Frames), fade=$($fade.ChangedAdjacentFrames)/$($fade.Frames), scale=$($scale.ChangedAdjacentFrames)/$($scale.Frames); reduced=$($reduced.ChangedAdjacentFrames)"
} finally {
    Stop-MotionRun $motionRun
    Stop-MotionRun $fadeRun
    Stop-MotionRun $scaleRun
    Stop-MotionRun $reducedRun
}
