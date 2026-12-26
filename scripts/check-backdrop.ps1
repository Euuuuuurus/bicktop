param(
    [switch]$SkipBuild,
    [switch]$KeepRunning,
    [switch]$ForceDownlevel
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$artifactDir = Join-Path $repoRoot 'artifacts\backdrop'
$buildTarget = Join-Path $repoRoot 'target\backdrop-gate'
New-Item -ItemType Directory -Path $artifactDir -Force | Out-Null

function Assert-True([bool]$Condition, [string]$Message) {
    if (-not $Condition) { throw "ASSERT FAILED: $Message" }
}

function Wait-Until([scriptblock]$Probe, [int]$TimeoutMs, [string]$Message) {
    $deadline = [DateTime]::UtcNow.AddMilliseconds($TimeoutMs)
    do {
        $value = & $Probe
        if ($value -is [bool] -and $value) { return }
        if ($value -is [IntPtr] -and $value -ne [IntPtr]::Zero) { return $value }
        if ($null -ne $value -and $value -isnot [bool] -and $value -isnot [IntPtr]) { return $value }
        Start-Sleep -Milliseconds 25
    } while ([DateTime]::UtcNow -lt $deadline)
    throw "TIMEOUT: $Message"
}

$nativeSource = @'
using System;
using System.Runtime.InteropServices;
using System.Text;

public static class BackdropNative {
    public delegate bool EnumProc(IntPtr hwnd, IntPtr lparam);
    public delegate IntPtr WndProc(IntPtr hwnd, uint message, IntPtr wparam, IntPtr lparam);

    [StructLayout(LayoutKind.Sequential)]
    public struct RECT { public int Left, Top, Right, Bottom; }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    public struct WNDCLASSEX {
        public uint cbSize, style;
        public WndProc proc;
        public int classExtra, windowExtra;
        public IntPtr instance, icon, cursor, background;
        public string menuName, className;
        public IntPtr iconSmall;
    }

    [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr value);
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc callback, IntPtr lparam);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetClassName(IntPtr hwnd, StringBuilder value, int capacity);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowText(IntPtr hwnd, StringBuilder value, int capacity);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hwnd, out RECT rect);
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr hwnd, out RECT rect);
    [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr hwnd, uint message, IntPtr wparam, IntPtr lparam);
    [DllImport("user32.dll")] public static extern bool DestroyWindow(IntPtr hwnd);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern ushort RegisterClassEx(ref WNDCLASSEX descriptor);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr CreateWindowEx(uint exStyle, string className, string title, uint style, int x, int y, int width, int height, IntPtr parent, IntPtr menu, IntPtr instance, IntPtr parameter);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hwnd, int command);
    [DllImport("user32.dll")] public static extern IntPtr DefWindowProc(IntPtr hwnd, uint message, IntPtr wparam, IntPtr lparam);
    [DllImport("user32.dll")] public static extern bool InvalidateRect(IntPtr hwnd, IntPtr rect, bool erase);
    [DllImport("user32.dll")] public static extern bool UpdateWindow(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern IntPtr GetDC(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern int ReleaseDC(IntPtr hwnd, IntPtr dc);
    [DllImport("gdi32.dll")] public static extern IntPtr CreateSolidBrush(int color);
    [DllImport("gdi32.dll")] public static extern bool DeleteObject(IntPtr value);
    [DllImport("user32.dll")] public static extern bool FillRect(IntPtr dc, ref RECT rect, IntPtr brush);

    static int red, green, blue;
    static bool stripes;
    static WndProc callback = WindowProcedure;
    static readonly string className = "Bicktop.BackdropProbe." + Guid.NewGuid().ToString("N");

    static BackdropNative() {
        SetProcessDpiAwarenessContext((IntPtr)(-4));
        var descriptor = new WNDCLASSEX();
        descriptor.cbSize = (uint)Marshal.SizeOf<WNDCLASSEX>();
        descriptor.proc = callback;
        descriptor.className = className;
        RegisterClassEx(ref descriptor);
    }

    static IntPtr WindowProcedure(IntPtr hwnd, uint message, IntPtr wparam, IntPtr lparam) {
        if (message == 0x0008 || message == 0x000F) {
            var bounds = new RECT();
            bounds.Left = -4000; bounds.Top = -4000; bounds.Right = 8000; bounds.Bottom = 8000;
            var dc = GetDC(hwnd);
            var background = CreateSolidBrush(Color(red, green, blue));
            FillRect(dc, ref bounds, background);
            DeleteObject(background);
            if (stripes) {
                var white = CreateSolidBrush(Color(245, 245, 245));
                for (int x = 0; x < 4000; x += 256) {
                    var band = new RECT();
                    band.Left = x; band.Top = -4000; band.Right = x + 128; band.Bottom = 8000;
                    FillRect(dc, ref band, white);
                }
                DeleteObject(white);
            }
            ReleaseDC(hwnd, dc);
            return message == 0x0008 ? (IntPtr)1 : IntPtr.Zero;
        }
        return DefWindowProc(hwnd, message, wparam, lparam);
    }

    static int Color(int r, int g, int b) { return r | (g << 8) | (b << 16); }

    public static IntPtr FindWindow(uint pid, string wantedClass) {
        IntPtr found = IntPtr.Zero;
        EnumWindows((hwnd, _) => {
            uint owner;
            GetWindowThreadProcessId(hwnd, out owner);
            if (owner != pid) return true;
            var value = new StringBuilder(128);
            GetClassName(hwnd, value, value.Capacity);
            if (value.ToString() == wantedClass) { found = hwnd; return false; }
            return true;
        }, IntPtr.Zero);
        return found;
    }

    public static string Text(IntPtr hwnd) {
        var value = new StringBuilder(4096);
        GetWindowText(hwnd, value, value.Capacity);
        return value.ToString();
    }

    public static RECT Bounds(IntPtr hwnd) { RECT value; GetWindowRect(hwnd, out value); return value; }
    public static RECT Client(IntPtr hwnd) { RECT value; GetClientRect(hwnd, out value); return value; }

    public static void Click(IntPtr hwnd, int x, int y) {
        var packed = (IntPtr)((y << 16) | (x & 0xffff));
        PostMessage(hwnd, 0x0201, (IntPtr)1, packed);
        PostMessage(hwnd, 0x0202, IntPtr.Zero, packed);
    }

    public static IntPtr CreateProbe(RECT bounds) {
        return CreateWindowEx(0x08000080, className, "", 0x90000000,
            bounds.Left, bounds.Top, bounds.Right - bounds.Left, bounds.Bottom - bounds.Top,
            IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero);
    }

    public static void ConfigureProbe(IntPtr hwnd, int r, int g, int b, bool useStripes) {
        red = r; green = g; blue = b; stripes = useStripes;
        InvalidateRect(hwnd, IntPtr.Zero, false);
        UpdateWindow(hwnd);
    }
}
'@
Add-Type -TypeDefinition $nativeSource

if (-not $SkipBuild) {
    $env:PATH = 'C:\Users\2j\.cargo\bin;' + $env:PATH
    & cargo build --release -p bicktop --target-dir $buildTarget --quiet
    if ($LASTEXITCODE -ne 0) { throw 'release build failed' }
}
$exe = Join-Path $buildTarget 'release\bicktop.exe'
Assert-True (Test-Path -LiteralPath $exe) 'release executable missing'

$runRoot = Join-Path ([IO.Path]::GetTempPath()) ('Bicktop.BackdropGate.' + [guid]::NewGuid().ToString('N'))
$dataDir = Join-Path $runRoot 'LocalAppData\Bicktop'
New-Item -ItemType Directory -Path $dataDir -Force | Out-Null
$settingsPath = Join-Path $dataDir 'settings.json'
$state = [ordered]@{
    schema_version = 4; animation_speed = 1.0; reduce_motion = $false
    tile_corner_radius_dip = 0.0; group_units = 6; tile_scale = 1.0
    enable_wide_tile = $false; default_tile_size = 'medium'; tile_color_mode = 'ThemeGray'
    transparency_enabled = $true; blur_sigma = 36.0; theme_color = '#CA6000'
    follow_system_theme = $false; tint_color = '#30343C'; tint_opacity = 0.18
    recent_custom_colors = @(); wallpaper_brightness = -0.15; wallpaper_saturation = 1.0
    noise = 0.0; auto_contrast = $true; background_source = 'image'
    background_effect = 'acrylic'; background_image_path = 'Z:\must-not-be-loaded.png'
    background_fit = 'fill'; background_solid_color = '#1B1F28'
    liquid_glass_radius_dip = 16.0; panel_radius_dip = 0.0
    background_transparency = 0.64; glass_tint_color = '#BFE6FF'
    glass_tint_opacity = 0.18; refraction_strength = 1.0
    sync_pinned_start_on_launch = $false; list_sort_mode = 'recent_use'
    list_sort_descending = $false; run_mode = 'start'; launch_on_startup = $false
    start_win_key_enabled = $false; start_hotkey = 'ctrl-alt-space'
    start_fullscreen = $false; start_width_dip = 860; start_height_dip = 720
    start_anchor = 'bottom-left'; start_animation = 'scale'
}

function Save-Settings {
    $temporary = "$settingsPath.tmp"
    [IO.File]::WriteAllText($temporary, ($state | ConvertTo-Json -Depth 6), [Text.UTF8Encoding]::new($false))
    Move-Item -LiteralPath $temporary -Destination $settingsPath -Force
}

function Capture-Bounds([BackdropNative+RECT]$Bounds) {
    $bitmap = [Drawing.Bitmap]::new($Bounds.Right - $Bounds.Left, $Bounds.Bottom - $Bounds.Top)
    $graphics = [Drawing.Graphics]::FromImage($bitmap)
    $graphics.CopyFromScreen($Bounds.Left, $Bounds.Top, 0, 0, $bitmap.Size)
    $graphics.Dispose()
    return $bitmap
}

function Compare-Bitmaps([Drawing.Bitmap]$Left, [Drawing.Bitmap]$Right, [int]$Step = 16, [int]$Threshold = 2) {
    $changed = 0; $samples = 0; $maximum = 0; $sum = 0
    for ($y = 8; $y -lt $Left.Height; $y += $Step) {
        for ($x = 8; $x -lt $Left.Width; $x += $Step) {
            $a = $Left.GetPixel($x, $y); $b = $Right.GetPixel($x, $y)
            $delta = [Math]::Abs([int]$a.R - [int]$b.R) + [Math]::Abs([int]$a.G - [int]$b.G) + [Math]::Abs([int]$a.B - [int]$b.B)
            $samples++; $sum += $delta; if ($delta -gt $Threshold) { $changed++ }; if ($delta -gt $maximum) { $maximum = $delta }
        }
    }
    return @{ Samples = $samples; Changed = $changed; Maximum = $maximum; Average = $sum / [Math]::Max(1, $samples) }
}

Save-Settings
$env:BICKTOP_POWER_DRYRUN = '1'
$env:BICKTOP_OPEN_DRYRUN = '1'
$env:BICKTOP_E2E_OBSERVE = '1'
$env:LOCALAPPDATA = Join-Path $runRoot 'LocalAppData'
if ($ForceDownlevel) { $env:BICKTOP_FORCE_DOWNLEVEL_BACKDROP = '1' } else { Remove-Item Env:BICKTOP_FORCE_DOWNLEVEL_BACKDROP -ErrorAction SilentlyContinue }
$stderrPath = Join-Path $artifactDir 'backdrop-stderr.txt'
$app = Start-Process -FilePath $exe -PassThru -WindowStyle Hidden -RedirectStandardError $stderrPath
$probe = [IntPtr]::Zero
$main = [IntPtr]::Zero

try {
    $main = Wait-Until { [BackdropNative]::FindWindow([uint32]$app.Id, 'Bicktop.NativeShell') } 5000 'main window'
    [BackdropNative]::PostMessage($main, 0x8008, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
    Wait-Until { ([BackdropNative]::Text($main) -match 'start_visible=1') -and ([BackdropNative]::Text($main) -match 'presenter=Windows Composition') } 5000 'live composition start'
    $bounds = [BackdropNative]::Bounds($main)
    $probe = [BackdropNative]::CreateProbe($bounds)
    [BackdropNative]::ShowWindow($probe, 4) | Out-Null

    [BackdropNative]::ConfigureProbe($probe, 240, 20, 20, $false)
    Start-Sleep -Milliseconds 180
    $red = Capture-Bounds $bounds
    [BackdropNative]::ConfigureProbe($probe, 20, 40, 240, $false)
    Start-Sleep -Milliseconds 180
    $blue = Capture-Bounds $bounds
    $red.Save((Join-Path $artifactDir 'live-red.png'))
    $blue.Save((Join-Path $artifactDir 'live-blue.png'))
    $live = Compare-Bitmaps $red $blue 24 8
    Assert-True ($live.Changed -gt 100 -and $live.Maximum -gt 80) "host backdrop did not follow the window behind Start: $($live | ConvertTo-Json -Compress)"
    $red.Dispose(); $blue.Dispose()

    [BackdropNative]::ConfigureProbe($probe, 10, 30, 80, $true)
    $state.blur_sigma = 0.5; Save-Settings
    Start-Sleep -Milliseconds 650
    $lowBlur = Capture-Bounds $bounds
    $state.blur_sigma = 64.0; Save-Settings
    Start-Sleep -Milliseconds 650
    $highBlur = Capture-Bounds $bounds
    $highBlur.Save((Join-Path $artifactDir 'blur-high.png'))
    $blur = Compare-Bitmaps $lowBlur $highBlur 12 2
    Assert-True ($blur.Changed -gt 80) "blur slider did not update the system compositor effect: $($blur | ConvertTo-Json -Compress)"
    $lowBlur.Dispose(); $highBlur.Dispose()

    [BackdropNative]::ConfigureProbe($probe, 240, 20, 20, $false)
    $state.blur_sigma = 12.0; $state.background_transparency = 0.18; Save-Settings
    Start-Sleep -Milliseconds 650
    $dense = Capture-Bounds $bounds
    $state.background_transparency = 0.86; Save-Settings
    Start-Sleep -Milliseconds 650
    $clear = Capture-Bounds $bounds
    $clear.Save((Join-Path $artifactDir 'transparency-clear.png'))
    $transparency = Compare-Bitmaps $dense $clear 18 3
    Assert-True ($transparency.Changed -gt 80 -and $transparency.Average -gt 3) "transparency slider did not change material opacity: $($transparency | ConvertTo-Json -Compress)"
    $dense.Dispose(); $clear.Dispose()

    [BackdropNative]::ConfigureProbe($probe, 10, 30, 80, $true)
    $state.background_effect = 'liquid'; $state.blur_sigma = 12.0
    $state.refraction_strength = 0.5; Save-Settings
    Start-Sleep -Milliseconds 700
    $flatGlass = Capture-Bounds $bounds
    $state.refraction_strength = 1.5; Save-Settings
    Start-Sleep -Milliseconds 700
    $refractedGlass = Capture-Bounds $bounds
    $refractedGlass.Save((Join-Path $artifactDir 'liquid-refracted.png'))
    $refraction = Compare-Bitmaps $flatGlass $refractedGlass 12 2
    Assert-True ($refraction.Changed -gt 80) "refraction slider did not update the live liquid-glass effect: $($refraction | ConvertTo-Json -Compress)"
    $flatGlass.Dispose(); $refractedGlass.Dispose()
    $state.refraction_strength = 1.0
    $state.background_effect = 'acrylic'; Save-Settings
    Start-Sleep -Milliseconds 650

    [BackdropNative]::ConfigureProbe($probe, 10, 220, 30, $false)
    if (-not $ForceDownlevel) {
        $state.panel_radius_dip = 24.0; $state.background_transparency = 0.20; $state.blur_sigma = 24.0; Save-Settings
        Start-Sleep -Milliseconds 650
        $rounded = Capture-Bounds $bounds
        $rounded.Save((Join-Path $artifactDir 'acrylic-rounded.png'))
        $corner = $rounded.GetPixel(2, 2)
        Assert-True ($corner.G -gt 180 -and $corner.R -lt 50 -and $corner.B -lt 60) "rounded corner outside backdrop leaked opaque frame: R=$($corner.R) G=$($corner.G) B=$($corner.B)"
        $rounded.Dispose()
        $state.panel_radius_dip = 0.0
    }

    $state.background_transparency = 0.45; $state.blur_sigma = 8.0
    $state.animation_speed = 0.1
    foreach ($animation in @('scale', 'slide', 'fade')) {
        $state.start_animation = $animation; Save-Settings
        Start-Sleep -Milliseconds 500
        if ([BackdropNative]::Text($main) -match 'start_visible=1') {
            [BackdropNative]::PostMessage($main, 0x8008, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
            Wait-Until { [BackdropNative]::Text($main) -match 'start_visible=0' } 4500 "hide animation $animation"
        }
        [BackdropNative]::PostMessage($main, 0x8008, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
        Start-Sleep -Milliseconds 350
        $early = Capture-Bounds $bounds
        Start-Sleep -Milliseconds 2600
        $final = Capture-Bounds $bounds
        $early.Save((Join-Path $artifactDir "animation-$animation-early.png"))
        $final.Save((Join-Path $artifactDir "animation-$animation-final.png"))
        if ($animation -eq 'fade') {
            $fadeDiff = Compare-Bitmaps $early $final 24 4
            Assert-True ($fadeDiff.Changed -gt 100 -and $fadeDiff.Maximum -gt 25) "fade animation faded the live backdrop with the UI: $($fadeDiff | ConvertTo-Json -Compress)"
        } else {
            $left = $early.GetPixel(8, 8); $right = $final.GetPixel(8, 8)
            $motionDelta = [Math]::Abs([int]$left.R - [int]$right.R) + [Math]::Abs([int]$left.G - [int]$right.G) + [Math]::Abs([int]$left.B - [int]$right.B)
            Assert-True ($motionDelta -gt 25) "$animation animation moved the live backdrop with the UI: delta=$motionDelta"
        }
        $early.Dispose(); $final.Dispose()
    }

    $state.animation_speed = 1.0; $state.start_animation = 'scale'; Save-Settings
    Start-Sleep -Milliseconds 600
    if ([BackdropNative]::Text($main) -match 'start_visible=0') {
        [BackdropNative]::PostMessage($main, 0x8008, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
    }
    Wait-Until { [BackdropNative]::Text($main) -match 'start_visible=1' } 2500 'restore Start'
    $client = [BackdropNative]::Client($main)
    $dpi = [BackdropNative]::GetDpiForWindow($main)
    $scale = [Math]::Max(1.0, $dpi / 96.0)
    [BackdropNative]::Click($main, [int](24 * $scale), [int]($client.Bottom - 72 * $scale))
    $settings = Wait-Until {
        $found = [BackdropNative]::FindWindow([uint32]$app.Id, 'Bicktop.Settings')
        if ($found -ne [IntPtr]::Zero -and [BackdropNative]::IsWindowVisible($found)) { return $found }
        return $null
    } 3000 'settings window'
    Assert-True ([BackdropNative]::IsWindowVisible($settings)) 'settings window not visible'
    [BackdropNative]::Click($settings, 320, 300)
    Start-Sleep -Milliseconds 180
    Assert-True ([BackdropNative]::Text($main) -match 'start_visible=1') 'operating Settings hid Start'
    [BackdropNative]::PostMessage($settings, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
    Start-Sleep -Milliseconds 180
    Assert-True ([BackdropNative]::Text($main) -match 'start_visible=1') 'closing Settings hid Start'

    Write-Host "backdrop ok: live=$($live.Changed)/$($live.Samples) blur=$($blur.Changed) transparency=$($transparency.Changed) refraction=$($refraction.Changed) settings=retained"
} finally {
    if ($probe -ne [IntPtr]::Zero) { [BackdropNative]::DestroyWindow($probe) | Out-Null }
    if (-not $KeepRunning) {
        if (-not $app.HasExited) { $app.CloseMainWindow() | Out-Null; Start-Sleep -Milliseconds 150 }
        if (-not $app.HasExited) { Stop-Process -Id $app.Id -Force }
    }
}
