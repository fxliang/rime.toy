param(
    [Parameter(Mandatory = $true)][string]$Executable,
    [switch]$Native,
    [switch]$Scroll,
    [switch]$Legacy,
    [switch]$Overlap,
    [switch]$Previews,
    [switch]$PreviewLayout,
    [string]$ConfigTemplate,
    [switch]$PageWheel,
    [switch]$WheelPosition,
    [switch]$Lifecycle,
    [switch]$PluginPaint,
    [switch]$FixedWindow,
    [switch]$PreviewBackground,
    [switch]$TransparentPreview,
    [switch]$WebPreview
)
# Desktop smoke check against an isolated config. Never points at the live UI file.
$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
$Executable = (Resolve-Path $Executable).Path
$Stage = Join-Path $Root ("target\settings-smoke-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path (Join-Path $Stage "backend") -Force | Out-Null
Copy-Item (Join-Path $Root "examples\lua-backends\abc.lua") (Join-Path $Stage "backend\abc.lua") -Recurse
if ($WebPreview) {
    Copy-Item (Join-Path $Root "examples\web-backends\example.web") (Join-Path $Stage "backend\example.web") -Recurse
    $Manifest = Join-Path $Stage "backend\example.web\backend.toml"
    [IO.File]::WriteAllText($Manifest, ([IO.File]::ReadAllText($Manifest) -replace '(?m)^name = .*$', 'name = "Web Example"'))
}
$Config = Join-Path $Stage "rime.toy.ui.toml"
$Original = "# smoke test: keep this comment`nbackend='abc'`n[backends.abc]`nfont_face='SimSun'`n"
if ($Legacy) {
    $Original = "# smoke test: keep this comment`nbackend='legacy'`n[backends.legacy.style]`nfont_face='Microsoft YaHei UI'`nfont_point=21`n[backends.legacy.style.layout]`ntype='horizontal'`nborder=3`n"
}
if ($Overlap) {
    $Original = "# smoke test: keep this comment`nbackend='legacy'`n[backends.legacy.style]`nhorizontal=true`nfont_point=40`n"
}
if ($ConfigTemplate) { $Original = [IO.File]::ReadAllText((Resolve-Path $ConfigTemplate).Path) }
if ($Lifecycle -or $PluginPaint -or $PreviewBackground) {
    # Use the matching build's known plugins, not the user's live root backend directory.
    $BuiltBackends = Join-Path (Split-Path -Parent $Executable) "backend"
    foreach ($Package in @("example.lua", "abc.lua", "example.horizontal", "example.vertical")) {
        $Source = Join-Path $BuiltBackends $Package
        if (-not (Test-Path (Join-Path $Source "backend.toml"))) {
            throw "Missing built plugin $Package; run the full build before desktop smoke tests."
        }
        Copy-Item $Source (Join-Path $Stage "backend") -Recurse -Force
    }
}
if ($TransparentPreview) {
    $Plugin = Join-Path $Stage "backend\transparent.smoke"
    New-Item -ItemType Directory -Path $Plugin -Force | Out-Null
    [IO.File]::WriteAllText((Join-Path $Plugin "backend.toml"), @'
id = "transparent.smoke"
name = "Transparent Smoke"
version = "0.1.0"
abi_version = 2
runtime = "lua"
module = "backend.lua"
[[settings]]
key = "renderer"
title = "Renderer"
reload = "restart_ui"
kind = { type = "enum", default = "direct_composition", values = ["direct_composition"] }
[[settings]]
key = "show_text"
title = "Show text"
reload = "live"
kind = { type = "boolean", default = true }
'@)
    [IO.File]::WriteAllText((Join-Path $Plugin "backend.lua"), @'
function render(model, context)
    local nodes = {{FillRect={rect={x=0,y=0,width=320,height=120},
        color={red=255,green=255,blue=255,alpha=96},corner_radius=0}}}
    if context.settings.show_text then
        nodes[#nodes+1] = {Text={rect={x=12,y=16,width=296,height=88},
            text=model.context.preedit.value, font={family="Microsoft YaHei UI",point_size=28},
            color={red=0,green=0,blue=0,alpha=255}}}
    end
    return {surfaces={{id="main",scene={size={width=320,height=120},
        background={red=0,green=0,blue=0,alpha=0},nodes=nodes,hit_regions={}},
        presentation={size={320,120},input_position=context.environment.anchor,
            scale=context.environment.scale}}}}
end
function pointer() return {} end
'@)
}
[IO.File]::WriteAllText($Config, $Original, [Text.UTF8Encoding]::new($false))
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, WindowsBase
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class SettingsSmokeNative {
    public struct Point { public int X,Y; }
    [DllImport("user32.dll")]
    private static extern IntPtr WindowFromPoint(Point point);
    public static string At(int x, int y) {
        var window = WindowFromPoint(new Point { X=x,Y=y });
        var name = new System.Text.StringBuilder(256);
        GetClassNameW(window, name, 256);
        return window.ToInt64() + " " + name.ToString();
    }
    public struct Rect { public int Left,Top,Right,Bottom; }
    [StructLayout(LayoutKind.Sequential)]
    private struct MonitorInfo { public int Size; public Rect Monitor, Work; public uint Flags; }
    [DllImport("user32.dll")]
    private static extern IntPtr MonitorFromWindow(IntPtr window, uint flags);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)]
    private static extern bool GetMonitorInfoW(IntPtr monitor, ref MonitorInfo info);
    public static bool FitsWorkArea(IntPtr window) {
        var info = new MonitorInfo { Size=Marshal.SizeOf(typeof(MonitorInfo)) };
        if (!GetMonitorInfoW(MonitorFromWindow(window, 2), ref info)) return false;
        Rect rect; GetWindowRect(window, out rect);
        return rect.Left >= info.Work.Left && rect.Top >= info.Work.Top &&
            rect.Right <= info.Work.Right && rect.Bottom <= info.Work.Bottom;
    }
    public static bool CanResizeOrMaximize(IntPtr window) {
        return (GetWindowLongW(window, -16) & (0x00040000 | 0x00010000)) != 0;
    }
    [DllImport("user32.dll")]
    public static extern bool GetClientRect(IntPtr window, out Rect rect);
    [DllImport("user32.dll")]
    public static extern bool GetWindowRect(IntPtr window, out Rect rect);
    [DllImport("user32.dll")]
    public static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")]
    public static extern bool IsZoomed(IntPtr window);
    [DllImport("user32.dll")]
    private static extern bool IsWindowEnabled(IntPtr window);
    [DllImport("user32.dll")]
    private static extern IntPtr GetParent(IntPtr window);
    public static long[] PreviewChildren(IntPtr viewport) {
        var result = new System.Collections.Generic.List<long>();
        EnumChildWindows(viewport, (window, data) => {
            if (GetParent(window) == viewport && IsWindowVisible(window)) {
                if (IsWindowEnabled(window)) throw new Exception("Preview child accepts input.");
                result.Add(window.ToInt64());
            }
            return true;
        }, IntPtr.Zero);
        return result.ToArray();
    }
    [DllImport("user32.dll")]
    public static extern IntPtr SendMessageW(IntPtr window, uint message, IntPtr wparam, IntPtr lparam);
    private delegate bool Callback(IntPtr window, IntPtr data);
    [DllImport("user32.dll")]
    private static extern bool EnumWindows(Callback callback, IntPtr data);
    [DllImport("user32.dll")]
    private static extern bool EnumChildWindows(IntPtr parent, Callback callback, IntPtr data);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)]
    public static extern IntPtr FindWindowExW(IntPtr parent, IntPtr after, string cls, string title);
    [DllImport("user32.dll")]
    private static extern bool ScreenToClient(IntPtr window, ref Point point);
    public static long[] ClientPoint(IntPtr window, int x, int y) {
        var point = new Point { X=x, Y=y };
        ScreenToClient(window, ref point);
        return new long[] { point.X, point.Y };
    }
    [DllImport("user32.dll")]
    private static extern IntPtr GetForegroundWindow();
    [DllImport("kernel32.dll")]
    private static extern uint GetCurrentThreadId();
    [DllImport("user32.dll")]
    private static extern bool AttachThreadInput(uint attach, uint attachTo, bool enabled);
    [DllImport("user32.dll")]
    private static extern bool BringWindowToTop(IntPtr window);
    [DllImport("user32.dll")]
    private static extern bool ShowWindow(IntPtr window, int command);
    [DllImport("user32.dll")]
    private static extern IntPtr SetFocus(IntPtr window);
    [StructLayout(LayoutKind.Sequential)]
    private struct MouseInput {
        public int dx, dy;
        public uint mouseData, dwFlags, time;
        public IntPtr dwExtraInfo;
    }
    [StructLayout(LayoutKind.Sequential)]
    private struct KeyboardInput {
        public ushort wVk, wScan;
        public uint dwFlags, time;
        public IntPtr dwExtraInfo;
    }
    [StructLayout(LayoutKind.Explicit)]
    private struct InputUnion {
        [FieldOffset(0)] public MouseInput mouse;
        [FieldOffset(0)] public KeyboardInput keyboard;
    }
    [StructLayout(LayoutKind.Sequential)]
    private struct KeyboardEvent {
        public uint type;
        public InputUnion data;
    }
    [DllImport("user32.dll", SetLastError = true)]
    private static extern uint SendInput(uint count, KeyboardEvent[] events, int size);
    public static bool SendUnicode(string text) {
        var events = new System.Collections.Generic.List<KeyboardEvent>();
        foreach (char character in text) {
            var down = new KeyboardEvent { type = 1 };
            down.data.keyboard.wScan = (ushort)character;
            down.data.keyboard.dwFlags = 0x0004;
            events.Add(down);
            var up = new KeyboardEvent { type = 1 };
            up.data.keyboard.wScan = (ushort)character;
            up.data.keyboard.dwFlags = 0x0004 | 0x0002;
            events.Add(up);
        }
        var array = events.ToArray();
        return SendInput((uint)array.Length, array, Marshal.SizeOf(typeof(KeyboardEvent))) == array.Length;
    }
    public static bool ActivateWindow(IntPtr window) {
        var foreground = GetForegroundWindow();
        uint pid;
        uint foregroundThread = GetWindowThreadProcessId(foreground, out pid);
        uint currentThread = GetCurrentThreadId();
        bool attached = foregroundThread != 0 && foregroundThread != currentThread &&
            AttachThreadInput(currentThread, foregroundThread, true);
        try {
            ShowWindow(window, 5);
            SetWindowPos(window, new IntPtr(-1), 0, 0, 0, 0, 3);
            SetWindowPos(window, new IntPtr(-2), 0, 0, 0, 0, 3);
            BringWindowToTop(window);
            SetForegroundWindow(window);
            SetFocus(window);
            return GetForegroundWindow() == window;
        } finally {
            if (attached) AttachThreadInput(currentThread, foregroundThread, false);
        }
    }
    [DllImport("user32.dll", CharSet=CharSet.Unicode)]
    private static extern int GetClassNameW(IntPtr window, System.Text.StringBuilder name, int count);
    [DllImport("user32.dll")]
    private static extern int GetWindowLongW(IntPtr window, int index);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)]
    private static extern int GetWindowTextW(IntPtr window, System.Text.StringBuilder name, int count);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)]
    public static extern IntPtr FindWindowW(string className, string title);
    [DllImport("user32.dll")]
    private static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
    [DllImport("user32.dll")]
    public static extern bool SetForegroundWindow(IntPtr window);
    [DllImport("user32.dll")]
    public static extern bool IsHungAppWindow(IntPtr window);
    [DllImport("user32.dll")]
    private static extern IntPtr GetDC(IntPtr window);
    [DllImport("user32.dll")]
    private static extern int ReleaseDC(IntPtr window, IntPtr dc);
    [DllImport("user32.dll")]
    private static extern int FillRect(IntPtr dc, ref Rect rect, IntPtr brush);
    [DllImport("user32.dll")]
    private static extern bool RedrawWindow(IntPtr window, IntPtr rect, IntPtr region, uint flags);
    [DllImport("gdi32.dll")]
    private static extern IntPtr CreateSolidBrush(uint color);
    [DllImport("gdi32.dll")]
    private static extern bool DeleteObject(IntPtr brush);
    public static void DamagePreview(IntPtr window) {
        Rect rect; GetClientRect(window, out rect);
        var dc = GetDC(window);
        var brush = CreateSolidBrush(0x00ff00ff);
        try { FillRect(dc, ref rect, brush); }
        finally { DeleteObject(brush); ReleaseDC(window, dc); }
        RedrawWindow(window, IntPtr.Zero, IntPtr.Zero, 0x101);
    }
    [DllImport("user32.dll")]
    public static extern bool SetWindowPos(IntPtr window, IntPtr after, int x, int y, int width, int height, uint flags);
    [DllImport("user32.dll")]
    public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")]
    public static extern void mouse_event(uint flags, uint dx, uint dy, uint data, UIntPtr extra);
    public static IntPtr FindSettings(int target) {
        IntPtr result = IntPtr.Zero;
        EnumWindows((window, data) => {
            uint owner; GetWindowThreadProcessId(window, out owner);
            var name = new System.Text.StringBuilder(256);
            GetClassNameW(window, name, 256);
            if (owner == target && name.ToString() == "Window Class") {
                result = window; return false;
            }
            return true;
        }, IntPtr.Zero);
        return result;
    }
    public static string[] VisibleProcessWindows(int target) {
        var result = new System.Collections.Generic.List<string>();
        EnumWindows((window, data) => {
            uint owner; GetWindowThreadProcessId(window, out owner);
            if (owner == target && IsWindowVisible(window)) {
                var name = new System.Text.StringBuilder(256);
                GetClassNameW(window, name, 256);
                var title = new System.Text.StringBuilder(256);
                GetWindowTextW(window, title, 256);
                result.Add(window.ToInt64() + " style=" + GetWindowLongW(window, -16).ToString("X8") +
                    " ex=" + GetWindowLongW(window, -20).ToString("X8") + " title=" + title + " " + name.ToString());
            }
            return true;
        }, IntPtr.Zero);
        return result.ToArray();
    }
    public static IntPtr FindPreview(int target) {
        IntPtr result = IntPtr.Zero;
        EnumChildWindows(FindSettings(target), (window, data) => {
            uint owner; GetWindowThreadProcessId(window, out owner);
            var name = new System.Text.StringBuilder(256);
            GetClassNameW(window, name, 256);
            if (owner == target && name.ToString() == "rime.toy.direct-composition.transparent" && IsWindowVisible(window)) {
                result = window; return false;
            }
            return true;
        }, IntPtr.Zero);
        return result;
    }
}
"@
$Process = Start-Process $Executable -ArgumentList @("--config", "`"$Config`"") -PassThru `
    -RedirectStandardError (Join-Path $Stage "stderr.txt") -RedirectStandardOutput (Join-Path $Stage "stdout.txt")
Write-Output "Artifacts: $Stage"

function Wait-For([scriptblock]$Read, [string]$Description) {
    $Deadline = [DateTime]::UtcNow.AddSeconds(15)
    do {
        $Process.Refresh()
        if ($Process.HasExited) { throw "Settings exited ($($Process.ExitCode)): $([IO.File]::ReadAllText((Join-Path $Stage 'stderr.txt')))" }
        $Value = & $Read
        if ($Value) { return $Value }
        Start-Sleep -Milliseconds 100
    } while ([DateTime]::UtcNow -lt $Deadline)
    throw "Timed out: $Description"
}
function Elements {
    $script:Window = [System.Windows.Automation.AutomationElement]::FromHandle($Handle)
    $script:Window.FindAll([System.Windows.Automation.TreeScope]::Descendants,
        [System.Windows.Automation.Condition]::TrueCondition)
}
function Find-Element([string]$Name, [string]$Type) {
    foreach ($Element in (Elements)) {
        $NameMatches = $Element.Current.Name -like "*$Name*"
        if ($Type -eq "Text" -and $Name -eq "Font family") { $NameMatches = $Element.Current.Name -eq "font_face" }
        if ($NameMatches -and $Element.Current.ControlType.ProgrammaticName -eq "ControlType.$Type") {
            return $Element
        }
    }
    return $null
}
function Activate-Settings {
    if (-not [SettingsSmokeNative]::ActivateWindow($Handle)) {
        throw "Could not bring the settings window to the foreground."
    }
    Start-Sleep -Milliseconds 100
}
function Click([string]$Name) {
    $Element = Wait-For { Find-Element $Name "Button" } $Name
    if ($Scroll -or $PageWheel -or $WheelPosition -or $Lifecycle -or $PluginPaint -or $WebPreview) {
        Activate-Settings
        $Bounds = $Element.Current.BoundingRectangle
        $null = [SettingsSmokeNative]::SetCursorPos([int]($Bounds.X + $Bounds.Width / 2), [int]($Bounds.Y + $Bounds.Height / 2))
        [SettingsSmokeNative]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero)
        [SettingsSmokeNative]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 200
        return
    }
    $Pattern = $null
    if ($Element.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$Pattern)) {
        $Pattern.Invoke()
    } elseif ($Element.TryGetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern, [ref]$Pattern)) {
        $Pattern.Toggle()
    } else { throw "$Name supports neither Invoke nor Toggle." }
}
function Native-Click([int]$X, [int]$Y) {
    $Point = [IntPtr](([int]($Y * $Scale) -shl 16) -bor [int]($X * $Scale))
    $null = [SettingsSmokeNative]::SendMessageW($Handle, 0x200, [IntPtr]::Zero, $Point)
    $null = [SettingsSmokeNative]::SendMessageW($Handle, 0x201, [IntPtr]1, $Point)
    Start-Sleep -Milliseconds 100
    $null = [SettingsSmokeNative]::SendMessageW($Handle, 0x202, [IntPtr]::Zero, $Point)
    Start-Sleep -Milliseconds 200
}
function Native-Click-Element([string]$Name, [string]$Type) {
    $Element = Wait-For { Find-Element $Name $Type } $Name
    $Bounds = $Element.Current.BoundingRectangle
    $Point = [SettingsSmokeNative]::ClientPoint($Handle,
        [int]($Bounds.X + $Bounds.Width / 2), [int]($Bounds.Y + $Bounds.Height / 2))
    Write-Output "Native click ${Name}: bounds=$($Bounds.X),$($Bounds.Y),$($Bounds.Width),$($Bounds.Height) client=$($Point[0]),$($Point[1]) scale=$Scale"
    Native-Click ([int]($Point[0] / $Scale)) ([int]($Point[1] / $Scale))
}
function Preview-Size {
    $Preview = [SettingsSmokeNative]::FindPreview($Process.Id)
    if ($Preview -eq [IntPtr]::Zero) { return $null }
    $Rect = [SettingsSmokeNative+Rect]::new()
    $null = [SettingsSmokeNative]::GetWindowRect($Preview, [ref]$Rect)
    return "$($Rect.Right - $Rect.Left)x$($Rect.Bottom - $Rect.Top)"
}
try {
    $Handle = Wait-For {
        $Process.Refresh()
        if ($Process.HasExited) { throw "Settings process exited: $($Process.ExitCode)" }
        $Candidate = [SettingsSmokeNative]::FindSettings($Process.Id)
        if ($Candidate -ne [IntPtr]::Zero) { $Candidate }
    } "main window"
    Activate-Settings
    # Let the initial work-area placement and CPUI accessibility bounds settle.
    Start-Sleep -Milliseconds 500
    $script:Window = [System.Windows.Automation.AutomationElement]::FromHandle($Handle)
    Write-Output "Window: $($script:Window.Current.Name)"
    if ($TransparentPreview) {
        Add-Type -AssemblyName System.Drawing
        foreach ($Theme in @("Dark", "Light", "Dark")) {
            if (Find-Element $Theme "Button") { Click $Theme }
            Click "Legacy"
            Click "Transparent Smoke"
            $null = Wait-For { (Elements | Where-Object { $_.Current.Name -eq "lua:transparent.smoke" }).Count -gt 0 } "transparent Lua page"
            $ShowText = Wait-For { Find-Element "Show text" "Button" } "sample text toggle"
            $Toggle = $ShowText.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern)
            if ($Toggle.Current.ToggleState -ne [System.Windows.Automation.ToggleState]::On) { $Toggle.Toggle() }
            Start-Sleep -Milliseconds 600
            $Viewport = [SettingsSmokeNative]::FindWindowExW($Handle, [IntPtr]::Zero, "rime.toy.settings.preview", $null)
            $Child = @([SettingsSmokeNative]::PreviewChildren($Viewport))[0]
            if (-not $Child) { throw "Transparent preview did not appear." }
            $R = [SettingsSmokeNative+Rect]::new()
            $null = [SettingsSmokeNative]::GetWindowRect([IntPtr]$Child, [ref]$R)
            $Bitmap = [Drawing.Bitmap]::new($R.Right - $R.Left, $R.Bottom - $R.Top)
            $Graphics = [Drawing.Graphics]::FromImage($Bitmap)
            try {
                $Graphics.CopyFromScreen($R.Left, $R.Top, 0, 0, $Bitmap.Size)
                $Reference = $Bitmap.GetPixel(6,6)
                $TextPixels = 0
                for ($Y = 12; $Y -lt $Bitmap.Height - 12; $Y += 2) {
                    for ($X = 12; $X -lt $Bitmap.Width - 12; $X += 2) {
                        $Pixel = $Bitmap.GetPixel($X,$Y)
                        if ([Math]::Abs([int]$Pixel.R - $Reference.R) -gt 3 -or
                            [Math]::Abs([int]$Pixel.G - $Reference.G) -gt 3 -or
                            [Math]::Abs([int]$Pixel.B - $Reference.B) -gt 3) { $TextPixels++ }
                    }
                }
                if ($TextPixels -lt 20) { throw "Transparent preview did not render the sample text." }
                Click "Show text"
                Start-Sleep -Milliseconds 600
                $Child = @([SettingsSmokeNative]::PreviewChildren($Viewport))[0]
                if (-not $Child) { throw "Transparent preview disappeared after changing its settings." }
                $null = [SettingsSmokeNative]::GetWindowRect([IntPtr]$Child, [ref]$R)
                $Graphics.CopyFromScreen($R.Left, $R.Top, 0, 0, $Bitmap.Size)
                $Mismatch = 0
                for ($Y = 12; $Y -lt $Bitmap.Height - 12; $Y += 2) {
                    for ($X = 12; $X -lt $Bitmap.Width - 12; $X += 2) {
                        $Pixel = $Bitmap.GetPixel($X,$Y)
                        if ([Math]::Abs([int]$Pixel.R - $Reference.R) -gt 3 -or
                            [Math]::Abs([int]$Pixel.G - $Reference.G) -gt 3 -or
                            [Math]::Abs([int]$Pixel.B - $Reference.B) -gt 3) { $Mismatch++ }
                    }
                }
                $Bitmap.Save((Join-Path $Stage "transparent-$Theme-cleared.png"))
                Write-Output "$Theme transparent Lua: reference=$Reference; stale text pixels=$Mismatch."
                if ($Mismatch -gt 0) { throw "Old text remains behind the translucent Lua panel." }
                if ($Theme -eq "Dark" -and $Reference.R -gt 190) { throw "Transparent panel still has a light backdrop." }
                if ($Theme -eq "Light" -and $Reference.R -lt 240) { throw "Transparent panel still has a dark backdrop." }
            } finally { $Graphics.Dispose(); $Bitmap.Dispose() }
        }
        if ([IO.File]::ReadAllText($Config) -ne $Original) { throw "Transparent preview test changed config." }
        Write-Output "PASS: translucent Lua erases old text and follows theme/backend changes; config unchanged."
        return
    }
    if ($PreviewBackground) {
        Add-Type -AssemblyName System.Drawing
        foreach ($Theme in @("Dark", "Light", "Dark")) {
            if (Find-Element $Theme "Button") { Click $Theme }
            foreach ($Mode in @(
                @{Name="Legacy"; Id="legacy"}, @{Name="ABC (Lua)"; Id="lua:abc.lua"},
                @{Name="Windows 11"; Id="eleven"}, @{Name="WASM Horizontal"; Id="wasm:example.horizontal"},
                @{Name="Windows 10"; Id="win10"}
            )) {
                Click $Mode.Name
                $null = Wait-For { (Elements | Where-Object { $_.Current.Name -eq $Mode.Id }).Count -gt 0 } "$($Mode.Name) selected"
                Start-Sleep -Milliseconds 700
                $Viewport = [SettingsSmokeNative]::FindWindowExW($Handle, [IntPtr]::Zero, "rime.toy.settings.preview", $null)
                $R = [SettingsSmokeNative+Rect]::new()
                $W = [SettingsSmokeNative+Rect]::new()
                $null = [SettingsSmokeNative]::GetWindowRect($Viewport, [ref]$R)
                $null = [SettingsSmokeNative]::GetWindowRect($Handle, [ref]$W)
                $Children = @([SettingsSmokeNative]::PreviewChildren($Viewport))
                if ($Children.Count -eq 0) { throw "$($Mode.Name) has no preview." }
                $Bounds = @($Children | ForEach-Object {
                    $B = [SettingsSmokeNative+Rect]::new()
                    $null = [SettingsSmokeNative]::GetWindowRect([IntPtr]$_, [ref]$B)
                    $B
                })
                $Reference = [Drawing.Bitmap]::new(1,1)
                $ReferenceGraphics = [Drawing.Graphics]::FromImage($Reference)
                $Bitmap = [Drawing.Bitmap]::new($R.Right - $R.Left, $R.Bottom - $R.Top)
                $Graphics = [Drawing.Graphics]::FromImage($Bitmap)
                try {
                    $ReferenceGraphics.CopyFromScreen($W.Left + 8, $W.Top + 120, 0, 0, $Reference.Size)
                    $Color = $Reference.GetPixel(0,0)
                    $Graphics.CopyFromScreen($R.Left, $R.Top, 0, 0, $Bitmap.Size)
                    $Samples = 0; $Mismatch = 0
                    for ($Y = 4; $Y -lt $Bitmap.Height - 4; $Y += 8) {
                        for ($X = 4; $X -lt $Bitmap.Width - 4; $X += 8) {
                            $Covered = @($Bounds | Where-Object {
                                $X + $R.Left -ge $_.Left - 2 -and $X + $R.Left -lt $_.Right + 2 -and
                                $Y + $R.Top -ge $_.Top - 2 -and $Y + $R.Top -lt $_.Bottom + 2
                            }).Count -gt 0
                            if ($Covered) { continue }
                            $Samples++
                            $Pixel = $Bitmap.GetPixel($X,$Y)
                            if ([Math]::Abs([int]$Pixel.R - $Color.R) -gt 3 -or
                                [Math]::Abs([int]$Pixel.G - $Color.G) -gt 3 -or
                                [Math]::Abs([int]$Pixel.B - $Color.B) -gt 3) { $Mismatch++ }
                        }
                    }
                    $Bitmap.Save((Join-Path $Stage "$Theme-$($Mode.Id.Replace(':','-')).png"))
                    Write-Output "$Theme $($Mode.Name): $Mismatch/$Samples background samples differ from $Color."
                    if ($Samples -lt 20 -or $Mismatch -gt 0) { throw "Preview background stayed stale after theme/backend change." }
                } finally {
                    $ReferenceGraphics.Dispose(); $Reference.Dispose()
                    $Graphics.Dispose(); $Bitmap.Dispose()
                }
            }
        }
        if ([IO.File]::ReadAllText($Config) -ne $Original) { throw "Background test changed config." }
        Write-Output "PASS: preview background follows themes and backend switches; config unchanged."
        return
    }
    if ($FixedWindow) {
        Start-Sleep -Milliseconds 500
        $Before = [SettingsSmokeNative+Rect]::new()
        $null = [SettingsSmokeNative]::GetWindowRect($Handle, [ref]$Before)
        if (-not [SettingsSmokeNative]::FitsWorkArea($Handle)) { throw "Settings window exceeds its monitor work area." }
        if ([SettingsSmokeNative]::CanResizeOrMaximize($Handle)) { throw "Settings still has resize/maximize styles." }
        if ((Elements | Where-Object { $_.Current.Name -in @("[ ]", "[]") }).Count -gt 0) { throw "Maximize button still exists." }
        $null = [SettingsSmokeNative]::SendMessageW($Handle, 0x112, [IntPtr]0xf030, [IntPtr]::Zero)
        $null = [SettingsSmokeNative]::SendMessageW($Handle, 0xa3, [IntPtr]2, [IntPtr]::Zero)
        Start-Sleep -Milliseconds 300
        $After = [SettingsSmokeNative+Rect]::new()
        $null = [SettingsSmokeNative]::GetWindowRect($Handle, [ref]$After)
        if ([SettingsSmokeNative]::IsZoomed($Handle) -or
            ($After.Right - $After.Left) -ne ($Before.Right - $Before.Left) -or
            ($After.Bottom - $After.Top) -ne ($Before.Bottom - $Before.Top)) {
            throw "Fixed window changed size after maximize/double-click."
        }
        # Model a window moved mostly off screen, then finish its native move.
        $null = [SettingsSmokeNative]::SetWindowPos($Handle, [IntPtr]::Zero, $Before.Left, -500, 0, 0, 0x15)
        $null = [SettingsSmokeNative]::SendMessageW($Handle, 0x232, [IntPtr]::Zero, [IntPtr]::Zero)
        Start-Sleep -Milliseconds 300
        if (-not [SettingsSmokeNative]::FitsWorkArea($Handle)) { throw "Window did not return into the work area." }
        if ([IO.File]::ReadAllText($Config) -ne $Original) { throw "Fixed-window test changed config." }
        Write-Output "PASS: fixed size, no maximize, title double-click ignored, window fits work area; config unchanged."
        return
    }
    if ($PluginPaint -or $WebPreview) {
        Add-Type -AssemblyName System.Drawing
        $Before = [SettingsSmokeNative+Rect]::new()
        $null = [SettingsSmokeNative]::GetWindowRect($Handle, [ref]$Before)
        $PaintPages = if ($WebPreview) { @("Web Example", "Legacy", "Web Example") } else { @("Lua Example", "WASM Horizontal", "WASM Vertical", "ABC (Lua)") }
        foreach ($Page in $PaintPages) {
            Click $Page
            $PageId = switch ($Page) {
                "Lua Example" { "lua:example.lua" }
                "WASM Horizontal" { "wasm:example.horizontal" }
                "WASM Vertical" { "wasm:example.vertical" }
                "ABC (Lua)" { "lua:abc.lua" }
                "Web Example" { "web:example.web" }
                "Legacy" { "legacy" }
            }
            $null = Wait-For { (Elements | Where-Object { $_.Current.Name -eq $PageId }).Count -gt 0 } "$Page selected"
            Start-Sleep -Milliseconds 800
            $Viewport = [SettingsSmokeNative]::FindWindowExW($Handle, [IntPtr]::Zero, "rime.toy.settings.preview", $null)
            if ($Page -eq "Web Example") {
                # Browser initialization now yields to the settings event loop;
                # selecting the page no longer implies its preview is ready.
                $null = Wait-For { @([SettingsSmokeNative]::PreviewChildren($Viewport)).Count -gt 0 } "Web preview loaded asynchronously"
                Start-Sleep -Milliseconds 600
            }
            $Children = @([SettingsSmokeNative]::PreviewChildren($Viewport))
            if ($Children.Count -eq 0) { throw "$Page has no preview surfaces." }
            if ($WebPreview) {
                $Bounds = [SettingsSmokeNative+Rect]::new()
                $null = [SettingsSmokeNative]::GetWindowRect($Viewport, [ref]$Bounds)
                foreach ($Child in $Children) {
                    $ChildBounds = [SettingsSmokeNative+Rect]::new()
                    $null = [SettingsSmokeNative]::GetWindowRect([IntPtr]$Child, [ref]$ChildBounds)
                    if ($ChildBounds.Left -lt $Bounds.Left -or $ChildBounds.Top -lt $Bounds.Top -or $ChildBounds.Right -gt $Bounds.Right -or $ChildBounds.Bottom -gt $Bounds.Bottom) {
                        throw "$Page escaped preview viewport."
                    }
                }
            }
            foreach ($Phase in @("initial", "repaint")) {
                if ($Phase -eq "repaint") {
                    foreach ($Child in $Children) { [SettingsSmokeNative]::DamagePreview([IntPtr]$Child) }
                    Start-Sleep -Milliseconds 600
                }
                foreach ($Child in $Children) {
                    $R = [SettingsSmokeNative+Rect]::new()
                    $null = [SettingsSmokeNative]::GetWindowRect([IntPtr]$Child, [ref]$R)
                    $Bitmap = [Drawing.Bitmap]::new($R.Right - $R.Left, $R.Bottom - $R.Top)
                    $Graphics = [Drawing.Graphics]::FromImage($Bitmap)
                    try {
                        $Graphics.CopyFromScreen($R.Left, $R.Top, 0, 0, $Bitmap.Size)
                        $Colors = [Collections.Generic.HashSet[int]]::new()
                        for ($Y = 2; $Y -lt $Bitmap.Height - 2; $Y += 2) {
                            for ($X = 2; $X -lt $Bitmap.Width - 2; $X += 2) {
                                $null = $Colors.Add($Bitmap.GetPixel($X, $Y).ToArgb())
                            }
                        }
                        $Bitmap.Save((Join-Path $Stage "$Page-$Phase-$Child.png"))
                        Write-Output "$Page $Phase surface ${Child}: $($Colors.Count) colors"
                        if ($Colors.Count -lt 12) { throw "$Page $Phase preview is blank or was not repainted." }
                    } finally { $Graphics.Dispose(); $Bitmap.Dispose() }
                }
            }
        }
        $After = [SettingsSmokeNative+Rect]::new()
        $null = [SettingsSmokeNative]::GetWindowRect($Handle, [ref]$After)
        if ($Before.Left -ne $After.Left -or $Before.Top -ne $After.Top) { throw "Paint test moved the window." }
        if ([IO.File]::ReadAllText($Config) -ne $Original) { throw "Paint test changed config." }
        Write-Output "PASS: plugin pixels appear and recover from damage without moving the window; config unchanged."
        return
    }
    if ($Lifecycle) {
        for ($Round = 0; $Round -lt 3; $Round++) {
            foreach ($Mode in @(
                @{Name="Legacy"; Id="legacy"}, @{Name="Lua Example"; Id="lua:example.lua"},
                @{Name="WASM Horizontal"; Id="wasm:example.horizontal"},
                @{Name="WASM Vertical"; Id="wasm:example.vertical"},
                @{Name="Windows 11"; Id="eleven"}, @{Name="ABC (Lua)"; Id="lua:abc.lua"},
                @{Name="Windows 10"; Id="win10"}
            )) {
                $Page = $Mode.Name
                Click $Page
                $null = Wait-For {
                    (Elements | Where-Object { $_.Current.Name -eq $Mode.Id }).Count -gt 0
                } "$Page actually selected"
                Start-Sleep -Milliseconds 600
                $Before = [SettingsSmokeNative+Rect]::new()
                $null = [SettingsSmokeNative]::GetWindowRect($Handle, [ref]$Before)
                $X = $Before.Left + 530
                $Y = $Before.Top + 32
                $null = [SettingsSmokeNative]::SetCursorPos($X, $Y)
                Start-Sleep -Milliseconds 100
                [SettingsSmokeNative]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero)
                Start-Sleep -Milliseconds 100
                for ($Step = 1; $Step -le 8; $Step++) {
                    $null = [SettingsSmokeNative]::SetCursorPos($X + $Step * 4, $Y + $Step * 2)
                    Start-Sleep -Milliseconds 40
                }
                [SettingsSmokeNative]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero)
                Start-Sleep -Milliseconds 700
                $After = [SettingsSmokeNative+Rect]::new()
                $null = [SettingsSmokeNative]::GetWindowRect($Handle, [ref]$After)
                $Windows = @([SettingsSmokeNative]::VisibleProcessWindows($Process.Id))
                Write-Output "Lifecycle $Round ${Page}: ($($Before.Left),$($Before.Top)) -> ($($After.Left),$($After.Top)); $($Windows -join '; ')"
                if ([SettingsSmokeNative]::IsHungAppWindow($Handle)) { throw "Settings hung after $Page." }
                if ($After.Left -eq $Before.Left -and $After.Top -eq $Before.Top) { throw "Title drag failed after $Page." }
                $Extra = @($Windows | Where-Object { $_ -notlike "* Winit Thread Event Target" })
                if ($Extra.Count -ne 1) { throw "Extra top-level window after $Page drag: $($Extra -join '; ')" }
                # Keep the next drag away from the edges of the test desktop.
                $null = [SettingsSmokeNative]::SetCursorPos(10, 10)
                $null = [SettingsSmokeNative]::SetWindowPos($Handle, [IntPtr]::Zero, 30, 30, 0, 0, 0x15)
                Start-Sleep -Milliseconds 300
            }
        }
        Add-Type -AssemblyName System.Drawing
        foreach ($Theme in @(@{Button="Dark"; Dark=$true}, @{Button="Light"; Dark=$false})) {
            Click $Theme.Button
            Start-Sleep -Milliseconds 700
            $Viewport = [SettingsSmokeNative]::FindWindowExW($Handle, [IntPtr]::Zero, "rime.toy.settings.preview", $null)
            $R = [SettingsSmokeNative+Rect]::new()
            $null = [SettingsSmokeNative]::GetWindowRect($Viewport, [ref]$R)
            $Bitmap = [Drawing.Bitmap]::new(4,4)
            $Graphics = [Drawing.Graphics]::FromImage($Bitmap)
            try {
                $Graphics.CopyFromScreen($R.Left + 3, $R.Top + 3, 0, 0, $Bitmap.Size)
                $Pixel = $Bitmap.GetPixel(1,1)
                Write-Output "Preview background $($Theme.Button): $Pixel"
                if ($Theme.Dark -and ($Pixel.R -gt 100 -or $Pixel.G -gt 100 -or $Pixel.B -gt 100)) {
                    throw "Preview background stayed light."
                }
                if (-not $Theme.Dark -and ($Pixel.R -lt 170 -or $Pixel.G -lt 170 -or $Pixel.B -lt 170)) {
                    throw "Preview background stayed dark."
                }
            } finally { $Graphics.Dispose(); $Bitmap.Dispose() }
        }
        if ([IO.File]::ReadAllText($Config) -ne $Original) { throw "Lifecycle test changed config." }
        Write-Output "PASS: repeated plugin/native switching, physical title dragging, no extra top-level windows, theme background; config unchanged."
        return
    }
    if ($PageWheel) {
        $Height = Wait-For { Find-Element "预览高度" "Spinner" } "preview height"
        $Height.GetCurrentPattern([System.Windows.Automation.RangeValuePattern]::Pattern).SetValue(320)
        Start-Sleep -Milliseconds 300
        for ($Round = 0; $Round -lt 20; $Round++) {
            $Page = @("Legacy", "Windows 10", "ABC", "Windows 11")[$Round % 4]
            Click $Page
            $WindowBounds = $script:Window.Current.BoundingRectangle
            $Label = Find-Element "Font family" "Text"
            $X = [int]($Label.Current.BoundingRectangle.X + 20)
            $Y = [int]($WindowBounds.Y + 160)
            $null = [SettingsSmokeNative]::SetCursorPos($X, $Y)
            for ($Index = 0; $Index -lt 30; $Index++) {
                [SettingsSmokeNative]::mouse_event(0x800, 0, 0, 120, [UIntPtr]::Zero)
            }
            Start-Sleep -Milliseconds 250
            $Before = (Find-Element "Font family" "Edit").Current.BoundingRectangle
            $null = [SettingsSmokeNative]::SetCursorPos($X, $Y)
            for ($Index = 0; $Index -lt 4; $Index++) {
                [SettingsSmokeNative]::mouse_event(0x800, 0, 0, [uint32]4294967176, [UIntPtr]::Zero)
                Start-Sleep -Milliseconds 80
            }
            Start-Sleep -Milliseconds 300
            $After = (Find-Element "Font family" "Edit").Current.BoundingRectangle
            Write-Output "Page wheel ${Round} ($Page): $Before -> $After, target $([SettingsSmokeNative]::At($X, $Y))"
            if ($After -eq $Before) { throw "Wheel failed after page switch $Round ($Page)." }
            $TopLevel = @([SettingsSmokeNative]::VisibleProcessWindows($Process.Id) |
                Where-Object { $_ -notlike "* Winit Thread Event Target" })
            if ($TopLevel.Count -ne 1) {
                throw "Page switch $Round ($Page) left extra top-level windows: $($TopLevel -join '; ')"
            }
        }
        if ([IO.File]::ReadAllText($Config) -ne $Original) { throw "Page/wheel interaction changed config." }
        Write-Output "PASS: wheel on each of Legacy/Windows 10/ABC/Windows 11 across twenty real page switches; config unchanged."
        return
    }
    if ($WheelPosition) {
        Click "Legacy"
        $Before = (Find-Element "Font family" "Edit").Current.BoundingRectangle
        $WindowBounds = $script:Window.Current.BoundingRectangle
        $X = [int]($Before.X - 40)
        $Y = [int]($WindowBounds.Y + 200)
        # Keep CPUI's preceding pointer at the sidebar. A wheel message carries
        # its own screen location, which must determine the destination.
        $Position = [IntPtr](($Y -shl 16) -bor ($X -band 0xffff))
        $Delta = [IntPtr]([long]0xff880000)
        for ($Index = 0; $Index -lt 4; $Index++) {
            $null = [SettingsSmokeNative]::SendMessageW($Handle, 0x20a, $Delta, $Position)
            Start-Sleep -Milliseconds 100
        }
        Start-Sleep -Milliseconds 300
        $After = (Find-Element "Font family" "Edit").Current.BoundingRectangle
        Write-Output "Wheel message position: $Before -> $After"
        if ($Before -eq $After) { throw "Wheel used the stale sidebar pointer instead of its event location." }
        Write-Output "PASS: wheel event position selects the form even before a mouse-move event."
        return
    }
    if ($PreviewLayout) {
        Add-Type -AssemblyName System.Drawing
        Click "Legacy"
        $null = Wait-For { Preview-Size } "initial preview"
        $Viewport = [SettingsSmokeNative]::FindWindowExW($Handle, [IntPtr]::Zero, "rime.toy.settings.preview", $null)
        for ($Round = 0; $Round -lt 3; $Round++) {
            foreach ($PreviewHeight in @(180, 240, 320)) {
                $Height = Find-Element "预览高度" "Spinner"
                $Height.GetCurrentPattern([System.Windows.Automation.RangeValuePattern]::Pattern).SetValue($PreviewHeight)
                Start-Sleep -Milliseconds 500
                # The viewport's blank corner must be painted, not a black
                # region left behind by a repositioned composition child.
                $R = [SettingsSmokeNative+Rect]::new()
                $null = [SettingsSmokeNative]::GetWindowRect($Viewport, [ref]$R)
                $Bitmap = [Drawing.Bitmap]::new(8,8)
                $Graphics = [Drawing.Graphics]::FromImage($Bitmap)
                try {
                    $Graphics.CopyFromScreen($R.Left + 2, $R.Top + 2, 0, 0, $Bitmap.Size)
                    $Pixel = $Bitmap.GetPixel(4,4)
                    if ($Pixel.R -lt 20 -and $Pixel.G -lt 20 -and $Pixel.B -lt 20) {
                        throw "Black viewport background after height change ($Round): $Pixel"
                    }
                } finally { $Graphics.Dispose(); $Bitmap.Dispose() }
                Click "收起预览"
                $null = Wait-For { -not [SettingsSmokeNative]::IsWindowVisible($Viewport) } "collapsed viewport hidden"
                Click "展开预览"
                $null = Wait-For { [SettingsSmokeNative]::IsWindowVisible($Viewport) } "expanded viewport visible"
            }
        }
        $Height = Find-Element "预览高度" "Spinner"
        $Height.GetCurrentPattern([System.Windows.Automation.RangeValuePattern]::Pattern).SetValue(240)
        $null = Wait-For {
            $R = [SettingsSmokeNative+Rect]::new()
            $null = [SettingsSmokeNative]::GetWindowRect($Viewport, [ref]$R)
            ($R.Bottom - $R.Top) -ge 220
        } "adjusted preview height"
        if ([IO.File]::ReadAllText($Config) -ne $Original) { throw "Preview layout check changed config." }
        Write-Output "PASS: nine preview height changes, collapse/expand and painted viewport background; config unchanged."
        return
    }
    if ($Previews) {
        $Previous = ""
        foreach ($Mode in @(
            @{Name="Legacy"; Minimum=1},
            @{Name="Windows 10"; Minimum=1},
            @{Name="Windows 11"; Minimum=1},
            @{Name="ABC"; Minimum=2},
            @{Name="ABC (Lua)"; Minimum=2}
        )) {
            Click $Mode.Name
            $Viewport = Wait-For {
                $Pane = [SettingsSmokeNative]::FindWindowExW($Handle, [IntPtr]::Zero, "rime.toy.settings.preview", $null)
                if ($Pane -ne [IntPtr]::Zero) { $Pane }
            } "preview viewport"
            $Handles = @(Wait-For {
                $Children = @([SettingsSmokeNative]::PreviewChildren($Viewport))
                if ($Children.Count -ge $Mode.Minimum -and ($Children -join ",") -ne $Previous) { $Children }
            } "$($Mode.Name) embedded surfaces")
            $ViewportBounds = [SettingsSmokeNative+Rect]::new()
            $null = [SettingsSmokeNative]::GetWindowRect($Viewport, [ref]$ViewportBounds)
            foreach ($Child in $Handles) {
                $Bounds = [SettingsSmokeNative+Rect]::new()
                $null = [SettingsSmokeNative]::GetWindowRect([IntPtr]$Child, [ref]$Bounds)
                if ($Bounds.Left -lt $ViewportBounds.Left -or $Bounds.Top -lt $ViewportBounds.Top -or
                    $Bounds.Right -gt $ViewportBounds.Right -or $Bounds.Bottom -gt $ViewportBounds.Bottom) {
                    throw "$($Mode.Name) preview escapes its viewport."
                }
            }
            $Previous = $Handles -join ","
            $TopLevel = @([SettingsSmokeNative]::VisibleProcessWindows($Process.Id) |
                Where-Object { $_ -notlike "* Winit Thread Event Target" })
            if ($TopLevel.Count -ne 1) {
                throw "$($Mode.Name) left extra top-level windows: $($TopLevel -join '; ')"
            }
            Write-Output "$($Mode.Name): $($Handles.Count) embedded, disabled surfaces contained."
        }
        if ([IO.File]::ReadAllText($Config) -ne $Original) { throw "Preview switching changed the config." }
        Write-Output "PASS: all native backends and multi-window Lua previews embedded without editing config."
        return
    }
    if ($Legacy) {
        Click "Legacy"
        $null = Wait-For { Find-Element "Label size" "Spinner" } "inherited label size"
        foreach ($Name in @("Font size", "Label size", "Comment size")) {
            $Control = Find-Element $Name "Spinner"
            Write-Output "$Name patterns: $(($Control.GetSupportedPatterns() | ForEach-Object ProgrammaticName) -join ', ')"
            $Pattern = $null
            if ($Control.TryGetCurrentPattern([System.Windows.Automation.RangeValuePattern]::Pattern, [ref]$Pattern)) {
                $Value = $Pattern.Current.Value
            } elseif ($Control.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$Pattern)) {
                $Value = $Pattern.Current.Value
            } else { throw "$Name has no readable value pattern." }
            if ([double]$Value -ne 21) { throw "$Name displayed $Value instead of 21." }
        }
        foreach ($Name in @("Font family", "Label font family", "Comment font family")) {
            $Value = (Find-Element $Name "Edit").GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).Current.Value
            if ($Value -ne "Microsoft YaHei UI") { throw "$Name did not load/inherit the configured font." }
        }
        $Layout = Find-Element "Layout type" "ComboBox"
        Write-Output "Layout patterns: $(($Layout.GetSupportedPatterns() | ForEach-Object ProgrammaticName) -join ', ')"
        if (-not $Layout) { throw "Layout dropdown missing." }
        $Value = $Layout.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).Current.Value
        if ($Value -ne "horizontal") { throw "Initial layout mismatch: $Value" }
        $Before = Wait-For { Preview-Size } "horizontal preview HWND"
        Click "Vertical text"
        $null = Wait-For {
            (Find-Element "Layout type" "ComboBox").GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).Current.Value -eq "vertical_text"
        } "linked vertical text layout"
        $After = Wait-For { $Size = Preview-Size; if ($Size -and $Size -ne $Before) { $Size } } "changed real preview dimensions"
        Write-Output "Preview: $Before -> $After"
        Click "Fullscreen candidate window"
        $null = Wait-For {
            (Find-Element "Layout type" "ComboBox").GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).Current.Value -eq "vertical_text+fullscreen"
        } "fullscreen layout"
        $Fullscreen = Wait-For { $Size = Preview-Size; if ($Size -and $Size -ne $After) { $Size } } "fitted fullscreen frame"
        Write-Output "Fullscreen preview: $Fullscreen"
        $Viewport = [SettingsSmokeNative]::FindWindowExW($Handle, [IntPtr]::Zero, "rime.toy.settings.preview", $null)
        if ($Viewport -eq [IntPtr]::Zero) { throw "Embedded viewport not found." }
        $ViewportBounds = [SettingsSmokeNative+Rect]::new()
        $null = [SettingsSmokeNative]::GetWindowRect($Viewport, [ref]$ViewportBounds)
        $null = Wait-For {
            $Preview = [SettingsSmokeNative]::FindPreview($Process.Id)
            if ($Preview -eq [IntPtr]::Zero) { return $null }
            $Bounds = [SettingsSmokeNative+Rect]::new()
            $null = [SettingsSmokeNative]::GetWindowRect($Preview, [ref]$Bounds)
            if ($Bounds.Left -ge $ViewportBounds.Left -and $Bounds.Top -ge $ViewportBounds.Top -and
                $Bounds.Right -le $ViewportBounds.Right -and $Bounds.Bottom -le $ViewportBounds.Bottom) { $true }
        } "fullscreen preview contained in viewport"
        $Save = Find-Element "保存" "Button"
        $Bounds = $Save.Current.BoundingRectangle
        $At = [SettingsSmokeNative]::At([int]($Bounds.X + 10), [int]($Bounds.Y + 10))
        if ($At -notlike "*Window Class") { throw "Preview covers Save: $At" }
        if ([IO.File]::ReadAllText($Config) -ne $Original) { throw "Preview wrote the config." }
        Write-Output "PASS: three font families/sizes, linked layout, embedded fullscreen preview containment, Save uncovered; file unchanged."
        return
    }
    if ($Scroll) {
        for ($Round = 0; $Round -lt 12; $Round++) {
            Click "通用"
            Click "ABC (Lua)"
            Click "Windows 11"
            if ($Round % 2 -eq 0) { Click "收起预览" } else { Click "展开预览" }
            Click "Legacy"
            $Font = Wait-For { Find-Element "Font family" "Edit" } "Legacy form"
            $WindowBounds = $script:Window.Current.BoundingRectangle
            # Hover a label inside the form, away from the separate preview HWND.
            $Label = Find-Element "Font family" "Text"
            $Rect = $Label.Current.BoundingRectangle
            $X = [int]($Rect.X + 20)
            $Y = [int]($WindowBounds.Y + 160)
            $null = [SettingsSmokeNative]::SetCursorPos($X, $Y)
            Start-Sleep -Milliseconds 200
            # Return to the top, even if this page retained its previous offset.
            for ($Index = 0; $Index -lt 30; $Index++) {
                [SettingsSmokeNative]::mouse_event(0x800, 0, 0, 120, [UIntPtr]::Zero)
            }
            Start-Sleep -Milliseconds 500
            if ($Round -gt 0 -and $Round -le 4) {
                $Target = switch ($Round) {
                    1 { Find-Element "Font family" "Edit" }
                    2 { Find-Element "Vertical text" "Button" }
                    3 { Find-Element "显示真实候选窗预览" "Button" }
                    4 { Find-Element "Font size" "Spinner" }
                }
                $TargetRect = $Target.Current.BoundingRectangle
                $null = [SettingsSmokeNative]::SetCursorPos([int]($TargetRect.X + 15), [int]($TargetRect.Y + $TargetRect.Height / 2))
                [SettingsSmokeNative]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero)
                [SettingsSmokeNative]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero)
                Start-Sleep -Milliseconds 200
                if ($Round -eq 3) {
                    $null = [SettingsSmokeNative]::SendMessageW($Handle, 0x100, [IntPtr]27, [IntPtr]::Zero)
                    $null = [SettingsSmokeNative]::SendMessageW($Handle, 0x101, [IntPtr]27, [IntPtr]::Zero)
                }
                if ($Round -eq 4) {
                    Add-Type -AssemblyName System.Windows.Forms
                    $Other = [Windows.Forms.Form]::new()
                    try {
                        $Other.Show()
                        $Other.Activate()
                        [Windows.Forms.Application]::DoEvents()
                        Start-Sleep -Milliseconds 250
                        $null = [SettingsSmokeNative]::SetForegroundWindow($Handle)
                        Start-Sleep -Milliseconds 250
                    } finally { $Other.Close(); $Other.Dispose() }
                }
                $null = [SettingsSmokeNative]::SetCursorPos($X, $Y)
                Start-Sleep -Milliseconds 200
            }
            $Before = (Find-Element "Font family" "Edit").Current.BoundingRectangle
            Write-Output "Wheel target: $([SettingsSmokeNative]::At($X, $Y))"
            for ($Index = 0; $Index -lt 5; $Index++) {
                [SettingsSmokeNative]::mouse_event(0x800, 0, 0, [uint32]4294967176, [UIntPtr]::Zero)
                Start-Sleep -Milliseconds 80
            }
            Start-Sleep -Milliseconds 500
            $After = (Find-Element "Font family" "Edit").Current.BoundingRectangle
            Write-Output "Scroll round ${Round}: font bounds $Before -> $After"
            if ($After -eq $Before) { throw "Legacy wheel stopped responding in round $Round." }
        }
        if ([IO.File]::ReadAllText($Config) -ne $Original) { throw "Scrolling changed the config." }
        Write-Output "PASS: Legacy wheel after twelve page/preview switches; isolated config unchanged."
        return
    }
    if ($Native) {
        $Rect = [SettingsSmokeNative+Rect]::new()
        $null = [SettingsSmokeNative]::GetClientRect($Handle, [ref]$Rect)
        $Scale = ($Rect.Right - $Rect.Left) / 1120.0
        Activate-Settings
        Native-Click-Element "ABC" "Button"
        Native-Click-Element "Font family" "Edit"
        $null = [SettingsSmokeNative]::SendMessageW($Handle, 0x100, [IntPtr]0x24, [IntPtr]::Zero) # Home.
        $null = [SettingsSmokeNative]::SendMessageW($Handle, 0x101, [IntPtr]0x24, [IntPtr]::Zero)
        for ($Index = 0; $Index -lt 40; $Index++) {
            $null = [SettingsSmokeNative]::SendMessageW($Handle, 0x100, [IntPtr]0x2e, [IntPtr]::Zero)
            $null = [SettingsSmokeNative]::SendMessageW($Handle, 0x101, [IntPtr]0x2e, [IntPtr]::Zero)
        }
        if (-not [SettingsSmokeNative]::SendUnicode("Microsoft YaHei UI")) {
            throw "Native form typing failed."
        }
        Start-Sleep -Milliseconds 300
        foreach ($Field in @("Font family", "Font size")) {
            $Pattern = $null
            $Control = Find-Element $Field "Edit"
            if (-not $Control) { $Control = Find-Element $Field "Spinner" }
            if ($Control -and $Control.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$Pattern)) {
                Write-Output "Native $Field value: $($Pattern.Current.Value)"
            }
        }
        Write-Output "Native status: $(@(Elements | Where-Object { $_.Current.Name -like '*失败*' -or $_.Current.Name -like '*更改*' } | ForEach-Object { $_.Current.Name }) -join '; ')"
        if ([IO.File]::ReadAllText($Config) -ne $Original) { throw "Draft editing wrote the file." }
        Native-Click-Element "通用" "Button"
        Native-Click-Element "ABC" "Button"
        Native-Click-Element "保存" "Button"
        $null = Wait-For { [IO.File]::ReadAllText($Config).Contains("Microsoft YaHei UI") } "native form save"
        if (-not [IO.File]::ReadAllText($Config).Contains("# smoke test: keep this comment")) { throw "Save lost comments." }
        Native-Click 100 267 # Lua manifest page; screenshot for manual review.
        Write-Output "PASS: native form edit, deferred save, draft retained across pages, comment preservation."
        return
    }
    Click "ABC"
    $Font = Wait-For { Find-Element "Font family" "Edit" } "ABC font editor"
    $Font.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).SetValue("Microsoft YaHei UI")
    $null = Wait-For { (Find-Element "保存" "Button").Current.IsEnabled } "dirty draft"
    if ([IO.File]::ReadAllText($Config) -ne $Original) { throw "Editing wrote the file before Save." }
    Click "通用"
    Click "ABC"
    $Font = Wait-For { Find-Element "Font family" "Edit" } "retained draft"
    if ($Font.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).Current.Value -ne "Microsoft YaHei UI") {
        throw "Switching pages lost the draft."
    }
    Click "保存"
    $null = Wait-For { [IO.File]::ReadAllText($Config).Contains("Microsoft YaHei UI") } "saved config"
    if (-not [IO.File]::ReadAllText($Config).Contains("# smoke test: keep this comment")) { throw "Save lost comments." }
    Click "ABC (Lua)"
    $null = Wait-For { Find-Element "Font family" "Edit" } "manifest-generated Lua form"
    $Names = (Elements | ForEach-Object { $_.Current.Name })
    [IO.File]::WriteAllLines((Join-Path $Stage "uia-names.txt"), [string[]]$Names, [Text.UTF8Encoding]::new($false))
    Write-Output "PASS: window, builtin form, deferred save, retained draft, comment preservation, Lua manifest form."
    Write-Output "Artifacts: $Stage"
} finally {
    if ($script:Window) {
        $Dump = @(Elements | ForEach-Object { "$($_.Current.ControlType.ProgrammaticName) | $($_.Current.Name)" })
        [IO.File]::WriteAllLines((Join-Path $Stage "uia-tree.txt"), [string[]]$Dump, [Text.UTF8Encoding]::new($false))
        Write-Output ($Dump | Select-Object -First 35)
        Add-Type -AssemblyName System.Drawing
        $Bounds = $script:Window.Current.BoundingRectangle
        if ($Bounds.Width -gt 0 -and $Bounds.Height -gt 0) {
            $Bitmap = [Drawing.Bitmap]::new([int]$Bounds.Width, [int]$Bounds.Height)
            $Graphics = [Drawing.Graphics]::FromImage($Bitmap)
            try {
                $Graphics.CopyFromScreen([int]$Bounds.X, [int]$Bounds.Y, 0, 0, $Bitmap.Size)
                $Bitmap.Save((Join-Path $Stage "window.png"), [Drawing.Imaging.ImageFormat]::Png)
            } finally { $Graphics.Dispose(); $Bitmap.Dispose() }
        }
    }
    if (-not $Process.HasExited) {
        $null = $Process.CloseMainWindow()
        if (-not $Process.WaitForExit(5000)) { $Process.Kill() }
    }
}
