param([switch]$SkipPackage)

$ErrorActionPreference = 'Stop'
$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$artifactDir = Join-Path $repoRoot 'artifacts\v3'
$logDir = Join-Path $artifactDir 'logs'
New-Item -ItemType Directory -Path $logDir -Force | Out-Null
$env:PATH = 'C:\Users\2j\.cargo\bin;' + $env:PATH
$env:BICKTOP_POWER_DRYRUN = '1'
$env:BICKTOP_OPEN_DRYRUN = '1'
$gateRoot = Join-Path ([IO.Path]::GetTempPath()) ('Bicktop.V3.Gates.' + [guid]::NewGuid().ToString('N'))
$unitData = Join-Path $gateRoot 'unit-localappdata'
New-Item -ItemType Directory -Path $unitData -Force | Out-Null
$env:LOCALAPPDATA = $unitData
$env:BICKTOP_DRYRUN_LOG = Join-Path $unitData 'dryrun-actions.jsonl'
$env:BICKTOP_RUN_KEY_OVERRIDE = 'Software\Bicktop\Tests\Gate-' + [guid]::NewGuid().ToString('N')

function Assert-True([bool]$Condition, [string]$Message) {
    if (-not $Condition) { throw "ASSERT FAILED: $Message" }
}

function Wait-Until([scriptblock]$Probe, [int]$TimeoutMs, [string]$Message) {
    $deadline = [DateTime]::UtcNow.AddMilliseconds($TimeoutMs)
    do {
        $value = & $Probe
        if ($value -is [bool] -and $value) { return $true }
        if ($value -is [IntPtr] -and $value -ne [IntPtr]::Zero) { return $value }
        if ($value -is [IntPtr]) { Start-Sleep -Milliseconds 5; continue }
        if ($null -ne $value -and $value -isnot [bool]) { return $value }
        Start-Sleep -Milliseconds 5
    } while ([DateTime]::UtcNow -lt $deadline)
    throw "TIMEOUT: $Message"
}

function Invoke-Cargo([string[]]$Arguments, [string]$Name) {
    $log = Join-Path $logDir ($Name + '.log')
    & cargo @Arguments *> $log
    if ($LASTEXITCODE -ne 0) { throw "cargo $($Arguments -join ' ') failed; see $log" }
}

function Invoke-BicktopExe([string[]]$Arguments, [string]$LogPath) {
    $info = [Diagnostics.ProcessStartInfo]::new()
    $info.FileName = $exe
    $info.UseShellExecute = $false
    $info.RedirectStandardOutput = $true
    $info.RedirectStandardError = $true
    foreach ($argument in $Arguments) { $info.ArgumentList.Add($argument) }
    $process = [Diagnostics.Process]::Start($info)
    $stdout = $process.StandardOutput.ReadToEnd()
    $stderr = $process.StandardError.ReadToEnd()
    $process.WaitForExit()
    [IO.File]::WriteAllText($LogPath, ($stdout + $stderr), [Text.UTF8Encoding]::new($false))
    if ($process.ExitCode -ne 0) { throw "Bicktop CLI failed ($($process.ExitCode)): $($Arguments -join ' ')" }
}

Write-Host '[V3 1/6] static source checks'
$forbidden = & rg -n -i '(ghostty|conpty|bicktop_vt|DesktopTerminal|split_ratio|\bMica\b)' Cargo.toml Cargo.lock crates scripts -g '*.rs' -g 'Cargo.toml' -g 'Cargo.lock' -g '*.ps1' -g '!scripts/check-V3.ps1'
if ($LASTEXITCODE -eq 0) { throw "forbidden legacy source found:`n$($forbidden -join "`n")" }
$oversized = Get-ChildItem -LiteralPath (Join-Path $repoRoot 'crates\bicktop\src') -Recurse -File -Filter '*.rs' | ForEach-Object {
    [pscustomobject]@{ Path = $_.FullName; Lines = (Get-Content -LiteralPath $_.FullName).Count }
} | Where-Object Lines -gt 800
Assert-True ($null -eq $oversized) "Shell source exceeds 800 lines: $($oversized.Path -join ', ')"

Write-Host '[V3 2/6] format, clippy, tests, release build'
Invoke-Cargo @('fmt','--all','--','--check') 'fmt'
Invoke-Cargo @('clippy','--workspace','--all-targets','--','-D','warnings') 'clippy'
Invoke-Cargo @('test','--workspace') 'test'
Invoke-Cargo @('build','--workspace','--release') 'release'
$exe = Join-Path $repoRoot 'target\release\bicktop.exe'
Assert-True (Test-Path -LiteralPath $exe) 'release executable missing'
$env:BICKTOP_MOTION_EXE = $exe
& (Join-Path $PSScriptRoot 'check-motion.ps1') -SkipBuild
Remove-Item Env:BICKTOP_MOTION_EXE

$nativeSource = @'
using System;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

public static class BicktopV3Native {
    public delegate bool EnumProc(IntPtr hwnd, IntPtr lparam);
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
    [StructLayout(LayoutKind.Sequential)] public struct KEYBDINPUT { public ushort wVk, wScan; public uint dwFlags, time; public UIntPtr dwExtraInfo; }
    [StructLayout(LayoutKind.Explicit, Size = 40)] public struct INPUT { [FieldOffset(0)] public uint type; [FieldOffset(8)] public KEYBDINPUT ki; }
    [DllImport("user32.dll")] public static extern bool SetThreadDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc callback, IntPtr lparam);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetClassName(IntPtr hwnd, StringBuilder value, int capacity);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowText(IntPtr hwnd, StringBuilder value, int capacity);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hwnd, out RECT rect);
    [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr hwnd, ref POINT point);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint dx, uint dy, uint data, UIntPtr extra);
    [DllImport("user32.dll")] public static extern bool ReleaseCapture();
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr hwnd, uint message, IntPtr wparam, IntPtr lparam);
    [DllImport("user32.dll")] public static extern IntPtr SendMessage(IntPtr hwnd, uint message, IntPtr wparam, IntPtr lparam);
    [DllImport("user32.dll", SetLastError = true)] public static extern uint SendInput(uint count, INPUT[] inputs, int size);
    [DllImport("user32.dll")] public static extern uint MapVirtualKey(uint code, uint mapType);
    [DllImport("user32.dll")] public static extern short GetAsyncKeyState(int virtualKey);

    private static string ClassOf(IntPtr hwnd) { var b = new StringBuilder(128); GetClassName(hwnd, b, b.Capacity); return b.ToString(); }
    public static IntPtr FindMain(uint pid) {
        IntPtr found = IntPtr.Zero;
        EnumWindows((hwnd, lparam) => {
            uint owner; GetWindowThreadProcessId(hwnd, out owner);
            if (owner == pid && ClassOf(hwnd) == "Bicktop.NativeShell") { found = hwnd; return false; }
            return true;
        }, IntPtr.Zero);
        return found;
    }
    public static string Title(IntPtr hwnd) { var b = new StringBuilder(2048); GetWindowText(hwnd, b, b.Capacity); return b.ToString(); }
    public static RECT Rect(IntPtr hwnd) { RECT rect; GetWindowRect(hwnd, out rect); return rect; }
    public static void Close(IntPtr hwnd) { PostMessage(hwnd, 0x0010u, IntPtr.Zero, IntPtr.Zero); }
    public static void SendKey(ushort key, bool up) {
        var input = new INPUT { type = 1 }; input.ki.wVk = key; input.ki.wScan = (ushort)MapVirtualKey(key, 0); input.ki.dwFlags = up ? 2u : 0u;
        if (SendInput(1, new[] { input }, Marshal.SizeOf(typeof(INPUT))) != 1) throw new InvalidOperationException("SendInput failed");
    }
    public static void SendWinSingle() { SendKey(0x5B, false); Thread.Sleep(25); SendKey(0x5B, true); }
    public static void SendBackupHotkey() {
        SendKey(0x11, false); SendKey(0x10, false); SendKey(0x20, false); Thread.Sleep(20);
        SendKey(0x20, true); SendKey(0x10, true); SendKey(0x11, true);
    }
    public static bool IsDown(ushort key) { return (GetAsyncKeyState(key) & 0x8000) != 0; }
    public static void ClickClient(IntPtr hwnd, int x, int y, bool twice) {
        var point = new POINT { X = x, Y = y }; ClientToScreen(hwnd, ref point); SetCursorPos(point.X, point.Y); Thread.Sleep(35);
        mouse_event(2, 0, 0, 0, UIntPtr.Zero); Thread.Sleep(30); mouse_event(4, 0, 0, 0, UIntPtr.Zero);
        if (twice) { Thread.Sleep(65); mouse_event(2, 0, 0, 0, UIntPtr.Zero); Thread.Sleep(30); mouse_event(4, 0, 0, 0, UIntPtr.Zero); }
    }
    public static void DragTopRight(IntPtr hwnd, int dx, int dy) {
        RECT rect = Rect(hwnd); int x = rect.Right - 2; int top = rect.Top + 2;
        SetCursorPos(x, top); Thread.Sleep(50); IntPtr packed = (IntPtr)(((top & 0xffff) << 16) | (x & 0xffff));
        ReleaseCapture(); PostMessage(hwnd, 0x00A1u, (IntPtr)17, packed); Thread.Sleep(60);
        SetCursorPos(x + dx, top + dy); mouse_event(1, 0, 0, 0, UIntPtr.Zero); Thread.Sleep(80); mouse_event(4, 0, 0, 0, UIntPtr.Zero);
    }
}
'@
Add-Type -TypeDefinition $nativeSource
[BicktopV3Native]::SetThreadDpiAwarenessContext([IntPtr](-4)) | Out-Null

function Start-BicktopState {
    param([string]$Mode, [hashtable]$ExtraSettings = @{}, [string]$Label)
    $root = Join-Path $gateRoot ('e2e-' + $Label + '-' + [guid]::NewGuid().ToString('N'))
    $appData = Join-Path $root 'LocalAppData'
    $dataDir = Join-Path $appData 'Bicktop'
    New-Item -ItemType Directory -Path $dataDir -Force | Out-Null
    $settings = @{ schema_version = 3; run_mode = $Mode; start_animation = 'slide'; start_hotkey = 'ctrl-shift-space'; start_win_key_enabled = $false }
    foreach ($key in $ExtraSettings.Keys) { $settings[$key] = $ExtraSettings[$key] }
    $board = @{
        schema_version = 2
        groups = @(@{ id = 'desktop'; title = 'Desktop'; collapsed = $false })
        tiles = @(@{ id = 'v3-open-target'; kind = 'app'; target = 'C:\Bicktop\DryRunTarget.exe'; title_override = 'V3 Target'; size = 'large'; group = 'desktop'; color_override = $null; live_enabled = $false; last_opened_unix_ms = $null })
    }
    [IO.File]::WriteAllText((Join-Path $dataDir 'settings.json'), ($settings | ConvertTo-Json -Depth 8 -Compress), [Text.UTF8Encoding]::new($false))
    [IO.File]::WriteAllText((Join-Path $dataDir 'tiles.json'), ($board | ConvertTo-Json -Depth 12 -Compress), [Text.UTF8Encoding]::new($false))
    $info = [Diagnostics.ProcessStartInfo]::new()
    $info.FileName = $exe; $info.Arguments = '--windowed'; $info.UseShellExecute = $false; $info.RedirectStandardOutput = $true; $info.RedirectStandardError = $true
    $info.EnvironmentVariables['LOCALAPPDATA'] = $appData
    $info.EnvironmentVariables['BICKTOP_POWER_DRYRUN'] = '1'; $info.EnvironmentVariables['BICKTOP_OPEN_DRYRUN'] = '1'
    $info.EnvironmentVariables['BICKTOP_DRYRUN_LOG'] = (Join-Path $dataDir 'dryrun-actions.jsonl')
    $info.EnvironmentVariables['BICKTOP_SINGLETON_NAME'] = 'Local\Bicktop.V3.' + [guid]::NewGuid().ToString('N')
    $info.EnvironmentVariables['BICKTOP_RUN_KEY_OVERRIDE'] = 'Software\Bicktop\Tests\V3-' + [guid]::NewGuid().ToString('N')
    $info.EnvironmentVariables['BICKTOP_E2E_OBSERVE'] = '1'
    $process = [Diagnostics.Process]::Start($info); $pidValue = [uint32]$process.Id
    $main = Wait-Until { [BicktopV3Native]::FindMain($pidValue) } 8000 'main window'
    return [pscustomobject]@{ Process = $process; Pid = $pidValue; Main = $main; Root = $root; DataDir = $dataDir; SettingsPath = (Join-Path $dataDir 'settings.json'); DryRun = (Join-Path $dataDir 'dryrun-actions.jsonl') }
}

function Stop-BicktopState([object]$State) {
    if ($null -eq $State -or $State.Process.HasExited) { return }
    $null = [BicktopV3Native]::Close($State.Main)
    if (-not $State.Process.WaitForExit(3000)) { $State.Process.Kill(); $null = $State.Process.WaitForExit() }
}

function Wait-Title([object]$State, [string]$Pattern, [int]$TimeoutMs = 4000) {
    try {
        return Wait-Until { ([BicktopV3Native]::Title($State.Main) -match $Pattern) } $TimeoutMs "title $Pattern"
    } catch {
        $stderr = if ($State.Process.HasExited -and -not $State.Process.StandardError.EndOfStream) { $State.Process.StandardError.ReadToEnd().Trim() } else { '' }
        throw "title '$Pattern' not observed; last title: '$([BicktopV3Native]::Title($State.Main))'; exited=$($State.Process.HasExited); stderr=$stderr"
    }
}
function Title-Value([object]$State, [string]$Name) {
    $title = [BicktopV3Native]::Title($State.Main)
    if ($title -notmatch ("(?:^| \| )" + [regex]::Escape($Name) + "=([^|]+)")) { throw "title missing $Name`: $title" }
    return $Matches[1].Trim()
}
function DryRun-Count([object]$State) {
    if (-not (Test-Path -LiteralPath $State.DryRun)) { return 0 }
    return @(Get-Content -LiteralPath $State.DryRun | Where-Object { $_ -match '"kind":"open"' }).Count
}
function Collect-Animation([object]$State, [string]$Name, [int]$TimeoutMs) {
    $seen = [Collections.Generic.HashSet[string]]::new()
    $deadline = [DateTime]::UtcNow.AddMilliseconds($TimeoutMs)
    do {
        $title = [BicktopV3Native]::Title($State.Main)
        if ($title -match 'animation=([^|]+) \| elapsed=([0-9]+) \| duration=([0-9]+)' -and $Matches[1].Trim() -eq $Name) {
            [void]$seen.Add($Matches[2])
            if ([int]$Matches[2] -ge [int]$Matches[3]) { break }
        }
        Start-Sleep -Milliseconds 4
    } while ([DateTime]::UtcNow -lt $deadline)
    return @($seen)
}

Write-Host '[V3 3/6] process-level desktop and start interaction checks'
$states = [Collections.Generic.List[object]]::new()
try {
    $desktop = Start-BicktopState -Mode 'desktop' -Label 'desktop'; $states.Add($desktop)
    Wait-Title $desktop 'mode=desktop' | Out-Null
    Assert-True ((Title-Value $desktop 'status_empty') -eq '1') ("desktop startup status must be empty: " + [BicktopV3Native]::Title($desktop.Main))
    $tileX = [int](Title-Value $desktop 'tile_x'); $tileY = [int](Title-Value $desktop 'tile_y')
    Assert-True ($tileX -gt 0 -and $tileY -gt 0) 'diagnostic tile point missing'
    [BicktopV3Native]::ClickClient($desktop.Main, $tileX, $tileY, $false)
    Wait-Title $desktop 'selected=0' 1000 | Out-Null
    Start-Sleep -Milliseconds 150
    Assert-True ((DryRun-Count $desktop) -eq 0) 'desktop single-click must only select'
    [BicktopV3Native]::ClickClient($desktop.Main, $tileX, $tileY, $true)
    $null = Wait-Until { (DryRun-Count $desktop) -ge 1 } 1500 'desktop double-click open record'
    Stop-BicktopState $desktop | Out-Null

    $hookSettings = @{ start_win_key_enabled = $true; start_fullscreen = $true; start_animation = 'slide' }
    $hook = Start-BicktopState -Mode 'start' -ExtraSettings $hookSettings -Label 'win'; $states.Add($hook)
    Wait-Title $hook 'mode=start .*winhook=1' | Out-Null
    Assert-True (-not [BicktopV3Native]::IsWindowVisible($hook.Main)) 'start must start hidden'
    # A Win press is deliberately held until release so combinations are not
    # mistaken for the single-key action; measure from that recognition edge.
    [BicktopV3Native]::SendKey(0x5B, $false); Start-Sleep -Milliseconds 25
    $watch = [Diagnostics.Stopwatch]::StartNew(); [BicktopV3Native]::SendKey(0x5B, $true)
    $null = Wait-Until { [BicktopV3Native]::IsWindowVisible($hook.Main) -and ([BicktopV3Native]::Title($hook.Main) -match 'start_visible=1') } 500 'Win summon first frame'
    $watch.Stop(); Assert-True ($watch.ElapsedMilliseconds -le 100) "Win-to-first-frame took $($watch.ElapsedMilliseconds) ms"
    $openFrames = Collect-Animation $hook 'start-open' 500
    Assert-True ($openFrames.Count -ge 5) "open animation exposed only $($openFrames.Count) frames"
    Assert-True (-not [BicktopV3Native]::IsDown(0x5B)) 'Win key remained down after summon'
    [BicktopV3Native]::SendWinSingle()
    $closeFrames = Collect-Animation $hook 'start-close' 400
    Assert-True ($closeFrames.Count -ge 5) "close animation exposed only $($closeFrames.Count) frames"
    $null = Wait-Until { -not [BicktopV3Native]::IsWindowVisible($hook.Main) } 1000 'Win second press hide'
    Assert-True (-not [BicktopV3Native]::IsDown(0x5B)) 'Win key remained down after hide'

    $openSettings = @{ start_win_key_enabled = $true; start_fullscreen = $true; start_animation = 'none' }
    $startOpen = Start-BicktopState -Mode 'start' -ExtraSettings $openSettings -Label 'open'; $states.Add($startOpen)
    Wait-Title $startOpen 'mode=start .*winhook=1' | Out-Null
    [BicktopV3Native]::SendWinSingle()
    Wait-Title $startOpen 'start_visible=1' 1200 | Out-Null
    $tileX = [int](Title-Value $startOpen 'tile_x'); $tileY = [int](Title-Value $startOpen 'tile_y')
    [BicktopV3Native]::ClickClient($startOpen.Main, $tileX, $tileY, $false)
    $null = Wait-Until { (DryRun-Count $startOpen) -ge 1 } 1500 'start single-click open record'
    $null = Wait-Until { -not [BicktopV3Native]::IsWindowVisible($startOpen.Main) } 1500 'start auto-hide after open'
    Stop-BicktopState $startOpen

    $partialSettings = @{ start_win_key_enabled = $true; start_fullscreen = $false; start_width_dip = 900; start_height_dip = 600; start_anchor = 'bottom-left'; start_animation = 'none' }
    $partial = Start-BicktopState -Mode 'start' -ExtraSettings $partialSettings -Label 'resize'; $states.Add($partial)
    Wait-Title $partial 'mode=start .*winhook=1' | Out-Null
    [BicktopV3Native]::SendWinSingle()
    Wait-Title $partial 'start_visible=1' 1200 | Out-Null
    [BicktopV3Native]::DragTopRight($partial.Main, -300, -200); Start-Sleep -Milliseconds 450
    [BicktopV3Native]::SendMessage($partial.Main, 0x0232u, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null; Start-Sleep -Milliseconds 350
    $saved = Get-Content -LiteralPath $partial.SettingsPath -Raw | ConvertFrom-Json
    Assert-True ([double]$saved.start_width_dip -ge 640 -and [double]$saved.start_width_dip -lt 900) 'partial width was not clamped and persisted'
    Assert-True ([double]$saved.start_height_dip -ge 480 -and [double]$saved.start_height_dip -lt 600) 'partial height was not clamped and persisted'
} finally {
    foreach ($state in $states) { Stop-BicktopState $state }
}

Write-Host '[V3 4/6] render visual evidence'
$renders = @(
    @('desktop.png','desktop','1920x1080','1.0','null','null'),
    @('start-custom.png','start-partial','960x640','1.0','custom','null'),
    @('start-acrylic.png','start-partial','960x640','1.0','acrylic','null'),
    @('start-liquid.png','start-partial','960x640','1.0','liquid','null'),
    @('start-animation-020.png','start-animation','960x640','1.0','custom','0.20'),
    @('start-animation-050.png','start-animation','960x640','1.0','custom','0.50'),
    @('start-animation-080.png','start-animation','960x640','1.0','custom','0.80')
)
foreach ($entry in $renders) {
    $arguments = @('--render-png',(Join-Path $artifactDir $entry[0]),'--scenario',$entry[1],'--size',$entry[2],'--scale',$entry[3])
    if ($entry[4] -ne 'null') { $arguments += @('--effect',$entry[4]) }
    if ($entry[5] -ne 'null') { $arguments += @('--t',$entry[5]) }
    Invoke-BicktopExe $arguments (Join-Path $logDir ($entry[0] + '.log'))
}
foreach ($page in @('general','appearance','tiles','list','about')) {
    Invoke-BicktopExe @('--render-settings-png',(Join-Path $artifactDir ('settings-' + $page + '.png')),'--page',$page) (Join-Path $logDir ('settings-' + $page + '.log'))
}
$pngs = Get-ChildItem -LiteralPath $artifactDir -File -Filter '*.png'
Assert-True ($pngs.Count -ge 12) 'missing generated V3 PNG evidence'
$smallPngs = @($pngs | Where-Object Length -lt 2048)
Assert-True ($smallPngs.Count -eq 0) 'suspiciously small PNG evidence'

if (-not $SkipPackage) {
    Write-Host '[V3 5/6] package release and verify contents'
    & (Join-Path $PSScriptRoot 'package-release.ps1') *> (Join-Path $logDir 'package.log')
    if ($LASTEXITCODE -ne 0) { throw 'release packaging failed' }
    $dist = Join-Path $repoRoot 'dist'
    $packagedExe = @(Get-ChildItem -LiteralPath $dist -Recurse -File -Filter 'bicktop.exe')
    Assert-True ($packagedExe.Count -eq 1) 'dist must contain exactly one bicktop.exe'
    Assert-True (-not (Get-ChildItem -LiteralPath $dist -Recurse -File | Where-Object Name -ieq 'ghostty-vt.dll')) 'dist contains removed VT runtime'
}
Write-Host '[V3 6/6] gates passed; visual review is recorded in artifacts/v3/REVIEW.md'
if (Test-Path -LiteralPath $gateRoot) { Remove-Item -LiteralPath $gateRoot -Recurse -Force }
