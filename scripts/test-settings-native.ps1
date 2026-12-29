param([Parameter(Mandatory = $true)][string]$Executable, [switch]$NoRedirect, [switch]$StartupOnly, [switch]$AsyncLoading, [switch]$PaintRegression)
# Uses isolated configuration and real HWNDs. Synthetic messages are not a
# substitute for physical keyboard/IME, actual monitor changes or pixel review.
$ErrorActionPreference = 'Stop'
if (@($StartupOnly, $AsyncLoading, $PaintRegression | Where-Object { $_ }).Count -gt 1) {
    throw 'Choose only one of -StartupOnly, -AsyncLoading or -PaintRegression.'
}
$Root = Split-Path -Parent $PSScriptRoot
$Executable = (Resolve-Path $Executable).Path
$Stage = Join-Path $Root ('target\settings-native-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $Stage | Out-Null
$Config = Join-Path $Stage 'rime.toy.ui.toml'
$Original = "# native smoke: preserve comment`nbackend='legacy'`n[backends.legacy.style]`nfont_point=18`n"
[IO.File]::WriteAllText($Config, $Original, [Text.UTF8Encoding]::new($false))
Add-Type -AssemblyName System.Drawing
Add-Type -ReferencedAssemblies System.Drawing @'
using System;
using System.Text;
using System.Runtime.InteropServices;
using System.Collections.Generic;
using System.Drawing;
public static class NativeSettingsTest {
    public struct Rect { public int Left, Top, Right, Bottom; }
    public struct Point { public int X, Y; }
    [StructLayout(LayoutKind.Sequential)]
    public struct MonitorInfo { public int Size; public Rect Monitor, Work; public uint Flags; }
    [DllImport("user32.dll")] static extern IntPtr MonitorFromWindow(IntPtr window,uint flags);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern bool GetMonitorInfoW(IntPtr monitor,ref MonitorInfo info);
    public static bool WindowFitsDpi(IntPtr window,int dpi) {
        var monitor=new MonitorInfo { Size=Marshal.SizeOf(typeof(MonitorInfo)) };
        if(!GetMonitorInfoW(MonitorFromWindow(window,2),ref monitor)) return false;
        Rect r; GetWindowRect(window,out r); var work=monitor.Work;
        int margin=(24*dpi+48)/96;
        return r.Left>=work.Left && r.Top>=work.Top && r.Right<=work.Right && r.Bottom<=work.Bottom &&
            r.Right-r.Left==Math.Min((1120*dpi+48)/96,work.Right-work.Left-margin) &&
            r.Bottom-r.Top==Math.Min((800*dpi+48)/96,work.Bottom-work.Top-margin);
    }
    public static bool PreviewVisibleWhenOpen(IntPtr window) {
        string caption=Text(GetDlgItem(window,103));
        if(caption.Length==0 || caption[0]!='\u6536') return true;
        foreach(var child in Children(window)) {
            if(Class(child)!="rime.toy.settings.preview") continue;
            Rect r; GetWindowRect(child,out r);
            return IsWindowVisible(child) && r.Bottom>r.Top;
        }
        return false;
    }
    [StructLayout(LayoutKind.Sequential, CharSet=System.Runtime.InteropServices.CharSet.Unicode)]
    public struct LogFont {
        public int Height, Width, Escapement, Orientation, Weight;
        public byte Italic, Underline, StrikeOut, CharSet, OutPrecision, ClipPrecision, Quality, PitchAndFamily;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst=32)] public string FaceName;
    }
    [StructLayout(LayoutKind.Sequential)]
    public struct ScrollInfo { public uint Size, Mask; public int Min, Max; public uint Page; public int Pos, Track; }
    public delegate bool EnumProc(IntPtr window, IntPtr data);
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc callback, IntPtr data);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr window, out uint pid);
    public static IntPtr FindMain(int pid) { var found=IntPtr.Zero; EnumWindows((h,p)=> { uint owner; GetWindowThreadProcessId(h,out owner); if(owner==pid && Class(h)=="rime.toy.settings.native") found=h; return true; },IntPtr.Zero); return found; }
    [DllImport("user32.dll")] public static extern bool EnumChildWindows(IntPtr parent, EnumProc callback, IntPtr data);
    [DllImport("user32.dll")] public static extern IntPtr GetParent(IntPtr window);
    [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr parent, int id);
    [DllImport("user32.dll")] public static extern int GetDlgCtrlID(IntPtr window);
    [DllImport("user32.dll")] public static extern int GetWindowLongW(IntPtr window, int index);
    [DllImport("user32.dll")] public static extern IntPtr GetWindow(IntPtr window, uint command);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassNameW(IntPtr window, StringBuilder value, int count);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowTextW(IntPtr window, StringBuilder value, int count);
    [DllImport("user32.dll", EntryPoint="SendMessageW", CharSet=CharSet.Unicode)] public static extern IntPtr SendText(IntPtr window, uint message, IntPtr wp, string value);
    [DllImport("user32.dll", EntryPoint="SendMessageW", CharSet=CharSet.Unicode)] public static extern IntPtr SendBuffer(IntPtr window, uint message, IntPtr wp, StringBuilder value);
    [DllImport("user32.dll")] public static extern IntPtr SendMessageW(IntPtr window, uint message, IntPtr wp, IntPtr lp);
    [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr window, uint message, IntPtr wp, IntPtr lp);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, out Rect rect);
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr window, out Rect rect);
    [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr window, ref Point point);
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr window, IntPtr after, int x, int y, int width, int height, uint flags);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")] public static extern bool IsWindowEnabled(IntPtr window);
    [DllImport("user32.dll")] public static extern IntPtr GetDC(IntPtr window);
    [DllImport("user32.dll")] public static extern int ReleaseDC(IntPtr window, IntPtr dc);
    [DllImport("gdi32.dll")] public static extern uint GetPixel(IntPtr dc, int x, int y);
    [DllImport("gdi32.dll")] public static extern uint SetPixel(IntPtr dc, int x, int y, uint color);
    [DllImport("user32.dll")] public static extern uint GetSysColor(int index);
    [DllImport("user32.dll")] static extern int FillRect(IntPtr dc, ref Rect rect, IntPtr brush);
    [DllImport("gdi32.dll")] static extern IntPtr CreateSolidBrush(uint color);
    [DllImport("gdi32.dll")] static extern bool DeleteObject(IntPtr value);
    static Bitmap Capture(IntPtr window) {
        Rect r; GetWindowRect(window,out r);
        var image=new Bitmap(r.Right-r.Left,r.Bottom-r.Top);
        using(var g=Graphics.FromImage(image)) g.CopyFromScreen(r.Left,r.Top,0,0,image.Size);
        return image;
    }
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int DrawTextW(IntPtr dc,string text,int count,ref Rect rect,uint flags);
    [DllImport("gdi32.dll")] static extern IntPtr SelectObject(IntPtr dc,IntPtr value);
    [DllImport("gdi32.dll", CharSet=CharSet.Unicode)] static extern IntPtr CreateFontIndirectW(ref LogFont font);
    public static bool WrappedNotes(IntPtr pane) {
        int count=0, multiline=0;
        foreach(var label in Children(pane)) {
            if(Class(label)!="Static" || (GetWindowLongW(label,-16)&0x2000)==0) continue;
            Rect r; GetClientRect(label,out r); int height=r.Bottom;
            // GDI handles belong to the target process. Recreate its LOGFONT
            // locally rather than silently measuring with our default font.
            LogFont description;
            GetObjectW(SendMessageW(label,0x31,IntPtr.Zero,IntPtr.Zero),Marshal.SizeOf(typeof(LogFont)),out description);
            var font=CreateFontIndirectW(ref description);
            var dc=GetDC(label); var old=SelectObject(dc,font);
            string text=Text(label);
            try { DrawTextW(dc,text,text.Length,ref r,0x400|0x10|0x2000|0x800); }
            finally { SelectObject(dc,old); DeleteObject(font); ReleaseDC(label,dc); }
            if(height<r.Bottom) throw new Exception("Description height="+height+" required="+r.Bottom+" text="+text);
            if(r.Bottom>Math.Abs(FontHeight(label))*1.5) multiline++;
            count++;
        }
        if(count!=3) throw new Exception("Expected three multiline descriptions, got "+count);
        Rect paneRect; GetClientRect(pane,out paneRect);
        return paneRect.Right>500 || multiline>0;
    }
    public static bool CleanGutters(IntPtr window) {
        foreach(int id in new[]{109,110}) {
            var frame=GetDlgItem(window,id);
            Rect r; GetClientRect(frame,out r);
            double scale=Math.Abs(FontHeight(frame))/14.0;
            using(var image=Capture(frame)) {
                if(image.Width!=r.Right || image.Height!=r.Bottom) return false;
                int background=ColorTranslator.FromWin32((int)GetSysColor(5)).ToArgb();
                for(int x=(int)(6*scale);x<=(int)(10*scale);x++) for(int y=(int)(22*scale);y<r.Bottom-(int)(8*scale);y++) if(image.GetPixel(x,y).ToArgb()!=background) return false;
            }
        }
        return true;
    }
    public static void MarkGutters(IntPtr window) {
        foreach(int id in new[]{109,110}) {
            var frame=GetDlgItem(window,id); var dc=GetDC(frame);
            Rect r; GetClientRect(frame,out r);
            double scale=Math.Abs(FontHeight(frame))/14.0;
            var brush=CreateSolidBrush(0xff00ff);
            var marker=new Rect { Left=(int)(6*scale), Right=(int)(10*scale)+1, Top=(int)(22*scale), Bottom=r.Bottom-(int)(8*scale) };
            try { FillRect(dc,ref marker,brush); }
            finally { DeleteObject(brush); ReleaseDC(frame,dc); }
        }
    }
    public static bool BottomBordersPresent(IntPtr window) {
        foreach(int id in new[]{109,110}) {
            var frame=GetDlgItem(window,id); Rect r; GetClientRect(frame,out r);
            int covered=0, total=0;
            using(var image=Capture(frame)) {
                if(image.Width!=r.Right || image.Height!=r.Bottom) return false;
                int background=ColorTranslator.FromWin32((int)GetSysColor(5)).ToArgb();
                for(int x=12;x<r.Right-12;x++) {
                    total++;
                    for(int y=r.Bottom-5;y<r.Bottom;y++) {
                        var pixel=image.GetPixel(x,y).ToArgb();
                        if(pixel!=background) { covered++; break; }
                    }
                }
            }
            // A short missing segment is still visibly broken; do not allow
            // ten percent of the bottom stroke to disappear unnoticed.
            if(total==0 || covered!=total) return false;
        }
        return true;
    }
    [DllImport("user32.dll", SetLastError=true)] public static extern IntPtr SendMessageTimeoutW(IntPtr window, uint message, IntPtr wp, IntPtr lp, uint flags, uint timeout, out IntPtr result);
    public static bool Responsive(IntPtr window) { IntPtr result; return SendMessageTimeoutW(window,0,IntPtr.Zero,IntPtr.Zero,2,1000,out result)!=IntPtr.Zero; }
    [DllImport("user32.dll")] public static extern bool GetScrollInfo(IntPtr window, int bar, ref ScrollInfo info);
    [DllImport("gdi32.dll", CharSet=CharSet.Unicode)] public static extern int GetObjectW(IntPtr handle, int size, out LogFont font);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window);
    // Cross-process GetWindowText does not reliably read live EDIT contents.
    public static string Text(IntPtr window) { var b=new StringBuilder(4096); SendBuffer(window,0xd,new IntPtr(b.Capacity),b); return b.ToString(); }
    public static string Class(IntPtr window) { var b=new StringBuilder(256); GetClassNameW(window,b,b.Capacity); return b.ToString(); }
    public static IntPtr[] Children(IntPtr parent) {
        var all=new List<IntPtr>(); EnumChildWindows(parent,(h,p)=>{ if(GetParent(h)==parent) all.Add(h); return true; },IntPtr.Zero); return all.ToArray();
    }
    public static IntPtr LabelEditor(IntPtr pane,string prefix) {
        foreach(var h in Children(pane)) if(Class(h)=="Static" && Text(h).StartsWith(prefix)) return GetWindow(h,2);
        throw new Exception("Missing field: "+prefix);
    }
    public static int FontHeight(IntPtr control) {
        var handle=SendMessageW(control,0x31,IntPtr.Zero,IntPtr.Zero); LogFont font;
        if(GetObjectW(handle,Marshal.SizeOf(typeof(LogFont)),out font)==0) throw new Exception("Missing font"); return font.Height;
    }
    public static void CompactRows(IntPtr pane) {
        int count=0;
        var window=GetParent(pane); var group=GetDlgItem(window,109);
        if(Class(group)!="Button" || (GetWindowLongW(group,-16)&15)!=7)
            throw new Exception("Missing native form GroupBox.");
        Rect g,form; GetWindowRect(group,out g); GetWindowRect(pane,out form);
        Rect sidebar; GetWindowRect(GetDlgItem(window,100),out sidebar);
         // The sidebar uses the same 16-DIP top inset as the current layout;
         // a GroupBox caption's font midline is not the list's top edge.
         var inset=Math.Abs(FontHeight(group))*16.0/14.0;
         var bottomInset=Math.Abs(FontHeight(group))*8.0/14.0;
         if(Math.Abs(g.Bottom-sidebar.Bottom-bottomInset)>2 || Math.Abs(sidebar.Top-g.Top-inset)>2)
             throw new Exception("Sidebar does not fit its GroupBox inset: top="+(sidebar.Top-g.Top)+" bottom="+(g.Bottom-sidebar.Bottom)+" expected="+inset+"/"+bottomInset);
        if(Text(group)!="Legacy") throw new Exception("GroupBox caption should show only the page display name.");
        if(form.Left<=g.Left || form.Right>=g.Right || form.Top<=g.Top || form.Bottom>=g.Bottom)
            throw new Exception("Scrollable form must fit inside the GroupBox.");
        for(var sibling=GetWindow(pane,3); sibling!=IntPtr.Zero; sibling=GetWindow(sibling,3))
            if(sibling==group) throw new Exception("GroupBox must not obscure the form in Z order.");
        if((GetWindowLongW(pane,-20)&0x02000000)==0 || (GetWindowLongW(window,-20)&0x02000000)!=0)
            throw new Exception("Double buffering must be limited to the native form subtree.");
        Rect bounds; GetClientRect(pane,out bounds); var origin=new Point(); ClientToScreen(pane,ref origin);
        foreach(var label in Children(pane)) {
            if(Class(label)!="Static") continue;
            var editor=GetWindow(label,2);
            var kind=Class(editor);
            if(kind!="Edit" && kind!="Button" && kind!="ComboBox") continue;
            Rect l,e; GetWindowRect(label,out l); GetWindowRect(editor,out e);
            if(l.Top!=e.Top || l.Right>=e.Left || e.Right<=e.Left)
                throw new Exception("Expected non-overlapping, single-line label/editor: "+Text(label));
            if(e.Right>origin.X+bounds.Right || l.Left<origin.X)
                throw new Exception("Editor extends beyond drawable client width: "+Text(label));
            var slider=GetWindow(editor,2);
            if(Class(slider)=="msctls_trackbar32") {
                Rect s; GetWindowRect(slider,out s);
                if(s.Top!=e.Top || s.Left<=l.Right || s.Right>=e.Left || s.Right<=s.Left)
                    throw new Exception("Numeric slider overlaps label/editor: "+Text(label));
            }
            count++;
        }
        if(count<10) throw new Exception("Expected a complete compact Legacy form.");
    }
    public static bool HasFieldTips(IntPtr pane) {
        bool found=false;
        uint pid; GetWindowThreadProcessId(pane,out pid);
        EnumWindows((h,p)=> {
            uint owner; GetWindowThreadProcessId(h,out owner);
            if(Class(h)=="tooltips_class32" && owner==pid &&
                SendMessageW(h,0x40d,IntPtr.Zero,IntPtr.Zero).ToInt32()>=10) found=true;
            return true;
        },IntPtr.Zero);
        return found;
    }
    public static void Dpi(IntPtr window,int dpi) {
        Rect rect; GetWindowRect(window,out rect); var memory=Marshal.AllocHGlobal(Marshal.SizeOf(typeof(Rect)));
        try { Marshal.StructureToPtr(rect,memory,false); SendMessageW(window,0x2e0,new IntPtr(dpi|(dpi<<16)),memory); }
        finally { Marshal.FreeHGlobal(memory); }
    }
    public static int ScrollPosition(IntPtr pane) {
        var info=new ScrollInfo { Size=(uint)Marshal.SizeOf(typeof(ScrollInfo)),Mask=0x17 };
        if(!GetScrollInfo(pane,1,ref info)) throw new Exception("Missing form scrollbar"); return info.Pos;
    }
}
'@
function Wait-Until([scriptblock]$Condition, [string]$Message) {
    $Deadline = [DateTime]::UtcNow.AddSeconds(30)
    while ($true) {
        # Atomic save can briefly hold the configuration file exclusively.
        # Retry that transient observation, not the UI action being tested.
        try { $Ready = & $Condition } catch [IO.IOException] { $Ready = $false }
        if ($Ready) { return }
        if ($Process.HasExited) { throw "Settings exited: $($Process.ExitCode)" }
        if ([DateTime]::UtcNow -gt $Deadline) {
            if ($script:LayoutError) { Write-Host "Last geometry error: $script:LayoutError" }
            Write-Host "Process id=$($Process.Id) title=$($Process.MainWindowTitle) handle=$($Process.MainWindowHandle)"
            if (Test-Path (Join-Path $Stage 'stderr.log')) { Get-Content (Join-Path $Stage 'stderr.log') | Write-Host }
            if ($null -ne $Window -and $Window -ne [IntPtr]::Zero) { foreach ($Child in [NativeSettingsTest]::Children($Window)) { Write-Host ([NativeSettingsTest]::Class($Child) + ': ' + [NativeSettingsTest]::Text($Child)) } }
            throw $Message
        }
        Start-Sleep -Milliseconds 20
    }
}
function Command([int]$Id, [int]$Code = 0) {
    [void][NativeSettingsTest]::PostMessageW($Window, 0x111, [IntPtr]($Id -bor ($Code -shl 16)), [IntPtr]::Zero)
}
$Launch = @{ FilePath = $Executable; ArgumentList = @('--config', ('"' + $Config + '"')); PassThru = $true }
if ($StartupOnly) { $Launch.Remove('ArgumentList') }
if (-not $NoRedirect) { $Launch.RedirectStandardError = Join-Path $Stage 'stderr.log' }
$LaunchClock = [Diagnostics.Stopwatch]::StartNew()
$Process = Start-Process @Launch
try {
    Wait-Until { $script:Window = [NativeSettingsTest]::FindMain($Process.Id); $Window -ne [IntPtr]::Zero } 'Settings did not create its main window.'
    Wait-Until { [NativeSettingsTest]::IsWindowVisible($Window) } 'Settings main window was not shown.'
    $VisibleMs = $LaunchClock.Elapsed.TotalMilliseconds
    if ($AsyncLoading -and -not [NativeSettingsTest]::Responsive($Window)) { throw 'Loading window did not respond.' }
    if ([NativeSettingsTest]::Class($Window) -ne 'rime.toy.settings.native') { throw 'Expected native frontend.' }
    [void][NativeSettingsTest]::SetForegroundWindow($Window)
    Wait-Until { $script:Sidebar = [NativeSettingsTest]::GetDlgItem($Window, 100); $Sidebar -ne [IntPtr]::Zero -and [NativeSettingsTest]::SendMessageW($Sidebar, 0x18b, [IntPtr]::Zero, [IntPtr]::Zero).ToInt32() -gt 1 } 'Sidebar did not initialize.'
    [pscustomobject]@{ VisibleMs = [Math]::Round($VisibleMs, 2); ReadyMs = [Math]::Round($LaunchClock.Elapsed.TotalMilliseconds, 2) } | ConvertTo-Json | Set-Content (Join-Path $Stage 'startup.json')
    if ($StartupOnly) {
        [void][NativeSettingsTest]::PostMessageW($Window, 0x10, [IntPtr]::Zero, [IntPtr]::Zero)
        if (-not $Process.WaitForExit(10000)) { throw 'Default startup did not close.' }
        'PASS: default arguments, visible native window, initialized sidebar, clean close; no configuration edited.' | Tee-Object -FilePath (Join-Path $Stage 'result.txt')
        Write-Host "Artifacts: $Stage"
        return
    }
    $Pane = [NativeSettingsTest]::Children($Window) | Where-Object { [NativeSettingsTest]::Class($_) -eq 'rime.toy.settings.form' } | Select-Object -First 1
    $Index = -1
    $Count = [NativeSettingsTest]::SendMessageW($Sidebar, 0x18b, [IntPtr]::Zero, [IntPtr]::Zero).ToInt32()
    # Native listbox text is available via LB_GETTEXT; retain Unicode.
    for ($i = 1; $i -lt $Count; $i++) {
        $Buffer = [Runtime.InteropServices.Marshal]::AllocHGlobal(4096)
        try {
            [void][NativeSettingsTest]::SendMessageW($Sidebar, 0x189, [IntPtr]$i, $Buffer)
            if ([Runtime.InteropServices.Marshal]::PtrToStringUni($Buffer) -match '(?i)legacy') { $Index = $i; break }
        } finally { [Runtime.InteropServices.Marshal]::FreeHGlobal($Buffer) }
    }
    if ($Index -lt 0) { throw 'Legacy page missing.' }
    if ($PaintRegression) {
        Wait-Until { [NativeSettingsTest]::CleanGutters($Window) } 'Startup text remained in GroupBox gutters.'
        Wait-Until { [NativeSettingsTest]::BottomBordersPresent($Window) } 'GroupBox bottom border was obscured.'
        foreach ($Dpi in @(96, 120, 144, 192, 96)) {
          [NativeSettingsTest]::Dpi($Window, $Dpi)
          $Expected = -[int][Math]::Floor((14 * $Dpi + 48) / 96)
           Wait-Until { [NativeSettingsTest]::FontHeight($Sidebar) -eq $Expected } "Sidebar font not scaled at DPI $Dpi."
           Wait-Until { [NativeSettingsTest]::WindowFitsDpi($Window,$Dpi) } "Window did not scale to fit the work area at DPI $Dpi."
          foreach ($PageIndex in @(0, $Index)) {
            [void][NativeSettingsTest]::SendMessageW($Sidebar, 0x186, [IntPtr]$PageIndex, [IntPtr]::Zero)
            Command 100 1
            $ExpectedTitle = if ($PageIndex -eq 0) { [char]0x901a + [string][char]0x7528 } else { 'Legacy' }
            Wait-Until { [NativeSettingsTest]::Text([NativeSettingsTest]::GetDlgItem($Window,109)) -eq $ExpectedTitle } 'Page switch did not finish.'
            if ($PageIndex -eq 0) {
                Wait-Until { [NativeSettingsTest]::WrappedNotes($Pane) } "General descriptions clipped or not wrapped at DPI $Dpi."
                if ($Dpi -eq 96) {
                    [void][NativeSettingsTest]::SetWindowPos($Window,[IntPtr]::Zero,0,0,720,800,6)
                    Wait-Until { [NativeSettingsTest]::WrappedNotes($Pane) } 'Narrow general descriptions did not reflow.'
                    [void][NativeSettingsTest]::SetWindowPos($Window,[IntPtr]::Zero,0,0,1120,800,6)
                }
            }
            for ($Round = 0; $Round -lt 6; $Round++) {
                [NativeSettingsTest]::MarkGutters($Window)
                Command 103
                Wait-Until { [NativeSettingsTest]::CleanGutters($Window) } 'Preview toggle left stale pixels in GroupBox gutters.'
                Wait-Until { [NativeSettingsTest]::BottomBordersPresent($Window) } 'Preview toggle erased a GroupBox bottom border.'
                if ($PageIndex -ne 0) {
                    Wait-Until { [NativeSettingsTest]::PreviewVisibleWhenOpen($Window) } "Open preview was hidden at DPI $Dpi."
                }
            }
          }
        }
        [void][NativeSettingsTest]::PostMessageW($Window, 0x10, [IntPtr]::Zero, [IntPtr]::Zero)
        if (-not $Process.WaitForExit(10000)) { throw 'Paint regression window did not close.' }
        'PASS: startup GroupBox gutters and uninterrupted bottom borders, sixty general/Legacy preview collapse/expand background erase/border cycles at synthetic 96/120/144/192 DPI, clean close.' | Tee-Object -FilePath (Join-Path $Stage 'result.txt')
        Write-Host ('Window test duration: {0:N2}s' -f $LaunchClock.Elapsed.TotalSeconds)
        Write-Host "Artifacts: $Stage"
        return
    }
    if ($AsyncLoading) {
        # Reload real data, then verify a parse failure preserves the displayed draft.
        $Updated = $Original.Replace('font_point=18', 'font_point=27')
        [IO.File]::WriteAllText($Config, $Updated, [Text.UTF8Encoding]::new($false))
        Command 102
        Start-Sleep -Milliseconds 300
        Wait-Until { [NativeSettingsTest]::IsWindowEnabled($Sidebar) } 'Reload did not finish.'
        if (-not [NativeSettingsTest]::Responsive($Window)) { throw 'Reload window did not respond.' }
        [void][NativeSettingsTest]::SendMessageW($Sidebar, 0x186, [IntPtr]$Index, [IntPtr]::Zero)
        Command 100 1
        Wait-Until { try { $script:Editor = [NativeSettingsTest]::LabelEditor($Pane, 'font_point '); [NativeSettingsTest]::Text($Editor) -eq '27' } catch { $false } } 'Reload did not refresh field values.'
        [IO.File]::WriteAllText($Config, 'async_invalid_key=true', [Text.UTF8Encoding]::new($false))
        Command 102
        Wait-Until { ([NativeSettingsTest]::Children($Window) | Where-Object { [NativeSettingsTest]::Class($_) -eq 'Static' -and [NativeSettingsTest]::Text($_).Contains('async_invalid_key') }).Count -gt 0 } 'Reload parse error was not displayed.'
        if (-not [NativeSettingsTest]::IsWindowEnabled($Sidebar) -or [NativeSettingsTest]::Text($Editor) -ne '27') { throw 'Failed reload discarded the old draft or left controls disabled.' }
        [void][NativeSettingsTest]::PostMessageW($Window, 0x10, [IntPtr]::Zero, [IntPtr]::Zero)
        if (-not $Process.WaitForExit(10000)) { throw 'Async reload window did not close.' }

        # A large comment-only document keeps the parser busy without plugins or
        # test delays in production code. Close as soon as the loading label exists.
        $Large = '# ' + ('x' * (16 * 1024 * 1024)) + "`nbackend='legacy'`n"
        [IO.File]::WriteAllText($Config, $Large, [Text.UTF8Encoding]::new($false))
        $Process = Start-Process @Launch
        Wait-Until { $script:Window = [NativeSettingsTest]::FindMain($Process.Id); $Window -ne [IntPtr]::Zero } 'Slow startup did not create a window.'
        if (-not [NativeSettingsTest]::Responsive($Window)) { throw 'Slow startup blocked the message loop.' }
        if ([NativeSettingsTest]::GetDlgItem($Window, 100) -ne [IntPtr]::Zero) { throw 'Slow-load close test missed the loading phase.' }
        [void][NativeSettingsTest]::PostMessageW($Window, 0x10, [IntPtr]::Zero, [IntPtr]::Zero)
        if (-not $Process.WaitForExit(3000)) { throw 'Closing during parsing waited for the worker.' }
        if ([IO.File]::ReadAllText($Config) -ne $Large) { throw 'Loading changed the configuration.' }
        'PASS: responsive startup, async reload refresh, failed reload preserves draft, close during large-document loading, no configuration writes.' | Tee-Object -FilePath (Join-Path $Stage 'result.txt')
        Write-Host "Artifacts: $Stage"
        return
    }
    [void][NativeSettingsTest]::SendMessageW($Sidebar, 0x186, [IntPtr]$Index, [IntPtr]::Zero)
    Command 100 1
    Wait-Until { try { $script:Editor = [NativeSettingsTest]::LabelEditor($Pane, 'font_point '); $true } catch { $false } } 'Legacy editors missing.'
    if ([NativeSettingsTest]::Class($Editor) -ne 'Edit') { throw 'Expected native EDIT control.' }
    Wait-Until { try { [NativeSettingsTest]::CompactRows($Pane); $true } catch { $script:LayoutError = $_.Exception.Message; $false } } 'Compact row layout did not finish.'
    Wait-Until { [NativeSettingsTest]::HasFieldTips($Pane) } 'Native field tooltips missing.'
    $Slider = [NativeSettingsTest]::GetWindow($Editor, 2)
    if ([NativeSettingsTest]::Class($Slider) -ne 'msctls_trackbar32') { throw 'Numeric trackbar missing.' }
    foreach ($Dpi in @(96, 120, 144, 192, 96)) {
        [NativeSettingsTest]::Dpi($Window, $Dpi)
        $Expected = -[int][Math]::Floor((14 * $Dpi + 48) / 96)
        Wait-Until { [NativeSettingsTest]::FontHeight($Editor) -eq $Expected } "Font not scaled at DPI $Dpi."
        $Rect = New-Object NativeSettingsTest+Rect
        [void][NativeSettingsTest]::GetWindowRect($Editor, [ref]$Rect)
        $ExpectedHeight = [int][Math]::Floor((28 * $Dpi + 48) / 96)
        if (($Rect.Bottom - $Rect.Top) -ne $ExpectedHeight) { throw "Editor height not scaled at DPI $Dpi." }
        Wait-Until { try { [NativeSettingsTest]::CompactRows($Pane); $true } catch { $script:LayoutError = $_.Exception.Message; $false } } "Compact rows overlap at DPI $Dpi."
    }
    foreach ($Width in @(720, 1280, 1106)) {
        [void][NativeSettingsTest]::SetWindowPos($Window, [IntPtr]::Zero, 0, 0, $Width, 800, 6)
        Wait-Until { try { [NativeSettingsTest]::CompactRows($Pane); $true } catch { $script:LayoutError = $_.Exception.Message; $false } } "Editors exceed client bounds at width $Width."
    }
    [void][NativeSettingsTest]::PostMessageW($Pane, 0x115, [IntPtr]3, [IntPtr]::Zero)
    Wait-Until { [NativeSettingsTest]::ScrollPosition($Pane) -gt 0 } 'Native form did not scroll.'
    Wait-Until { try { [NativeSettingsTest]::CompactRows($Pane); $true } catch { $script:LayoutError = $_.Exception.Message; $false } } 'Compact rows overlap after scrolling.'
    [void][NativeSettingsTest]::SendText($Editor, 0xc, [IntPtr]::Zero, '-')
    [void][NativeSettingsTest]::SendMessageW($Pane, 0x111, [IntPtr]([NativeSettingsTest]::GetDlgCtrlID($Editor) -bor (768 -shl 16)), $Editor)
    Start-Sleep -Milliseconds 250
    Command 101
    Start-Sleep -Milliseconds 250
    if ([IO.File]::ReadAllText($Config) -ne $Original) { throw 'Invalid input was saved.' }
    [void][NativeSettingsTest]::SendText($Editor, 0xc, [IntPtr]::Zero, '25')
    [void][NativeSettingsTest]::SendMessageW($Pane, 0x111, [IntPtr]([NativeSettingsTest]::GetDlgCtrlID($Editor) -bor (768 -shl 16)), $Editor)
    Wait-Until { [NativeSettingsTest]::Text($Window).EndsWith('*') } 'Edit did not mark draft dirty.'
    Wait-Until { [NativeSettingsTest]::SendMessageW($Slider, 0x400, [IntPtr]::Zero, [IntPtr]::Zero).ToInt32() -eq 24 } 'Numeric typing did not update trackbar.'
    # TBM_SETPOS + WM_HSCROLL exercise the same draft path as a trackbar gesture.
    [void][NativeSettingsTest]::SendMessageW($Slider, 0x405, [IntPtr]1, [IntPtr]34)
    [void][NativeSettingsTest]::SendMessageW($Pane, 0x114, [IntPtr]5, $Slider)
    try {
        Wait-Until { [NativeSettingsTest]::Text($Editor) -eq '35' } 'Trackbar did not update numeric editor.'
    } catch {
        Write-Host "Trackbar position=$([NativeSettingsTest]::SendMessageW($Slider, 0x400, [IntPtr]::Zero, [IntPtr]::Zero)) editor=$([NativeSettingsTest]::Text($Editor)) handle=$Editor"
        throw
    }
    # Switch away/back to verify drafts are not owned by the destroyed HWNDs.
    [void][NativeSettingsTest]::SendMessageW($Sidebar, 0x186, [IntPtr]::Zero, [IntPtr]::Zero); Command 100 1
    Start-Sleep -Milliseconds 250
    [void][NativeSettingsTest]::SendMessageW($Sidebar, 0x186, [IntPtr]$Index, [IntPtr]::Zero); Command 100 1
    Wait-Until { try { $script:Editor = [NativeSettingsTest]::LabelEditor($Pane, 'font_point '); [NativeSettingsTest]::Text($Editor) -eq '35' } catch { $false } } 'Draft lost after page switch.'
    if ([IO.File]::ReadAllText($Config) -ne $Original) { throw 'Draft changed disk before Save.' }
    Command 101
    Wait-Until { [IO.File]::ReadAllText($Config) -match 'font_point\s*=\s*35' } 'Save failed.'
    if ([IO.File]::ReadAllText($Config) -notmatch '# native smoke: preserve comment') { throw 'Comment was lost.' }
    [void][NativeSettingsTest]::PostMessageW($Window, 0x10, [IntPtr]::Zero, [IntPtr]::Zero)
    if (-not $Process.WaitForExit(10000)) { throw 'Clean close timed out.' }
    if ($null -ne $Process.ExitCode -and $Process.ExitCode -ne 0) { throw "Settings exited with $($Process.ExitCode)." }
    'PASS: native HWNDs, GroupBox bounds/insets, concise caption, form-only double buffering, compact rows, tooltip registration, slider/edit synchronization, drawable client bounds at multiple widths, synthetic 96/120/144/192 DPI scaling, scroll, invalid input, drafts, save/comment preservation, close.' | Tee-Object -FilePath (Join-Path $Stage 'result.txt')
    Write-Host "Artifacts: $Stage"
} finally {
    if (-not $Process.HasExited) { Stop-Process -Id $Process.Id -Force }
}
