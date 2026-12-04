<#
.SYNOPSIS
  Drive Monoptah Native Dev through Windows UI Automation and capture its window.

.DESCRIPTION
  Used to keep the native-ui kit faithful to the real app (design.md §4).
  Targets the Native Dev build (exe under target\native-dev) so captures never show
  the installed app's real data. Pass -ProcessId to pick another process explicitly
  (for example an installed build started with MONOCODE_NATIVE_DATA_DIR and --dev-data).

  Steps run in this order: -Size, -Invoke, -Focus, -Click, -RightClick, -Hover, -Wheel,
  -Text, -Keys, then the capture (-Out, -Crop, -CropElement). Each step waits -WaitMs.

  Points: every pointer option takes either "x,y" in window pixels (the same pixels as a
  capture of the window, origin at its top-left corner) or a UIA element name (wildcards
  allowed), which resolves to the element's centre.

  Safety: before any real mouse or keyboard input the script brings the target window to
  the foreground and refuses to continue if the foreground window, or the window under the
  pointer, belongs to another process. Input never lands in another app.

.EXAMPLE
  ./capture.ps1 -List                                  # print the named UIA elements (with -Rects: bounds)
  ./capture.ps1 -Out chat-empty                        # capture as it is now
  ./capture.ps1 -Invoke "Toggle right sidebar*" -Out right-explorer
  ./capture.ps1 -Keys "^k" -Out search-panel           # send keys, then capture
  ./capture.ps1 -Size 1440,900                         # resize the window first
  ./capture.ps1 -Click 130,408 -Out sidebar-selected   # left click at window pixel 130,408
  ./capture.ps1 -RightClick 130,408 -Out row-menu      # right click (context menu)
  ./capture.ps1 -Hover "Send" -Out send-hover          # move the pointer, no click
  ./capture.ps1 -Hover 900,600 -Wheel -5 -Out scrolled # wheel 5 notches down at a point
  ./capture.ps1 -Focus "Message composer" -Keys "hello" -Out draft
  ./capture.ps1 -Out menu -Crop 500,480,600,560        # also saves menu-crop.png
  ./capture.ps1 -Out composer -CropElement "Message composer" -Pad 24
#>
param(
  [string[]]$Invoke = @(),          # UIA element names (wildcards allowed), invoked in order
  [string]$Focus = "",              # UIA element name to give keyboard focus (SetFocus, else click)
  [string[]]$Click = @(),           # points to left-click, in order ("x,y" or UIA name)
  [string]$RightClick = "",         # point to right-click
  [string]$Hover = "",              # point to move the pointer to (stays there for the capture)
  [int]$Wheel = 0,                  # wheel notches at the -Hover point (or window centre): + up, - down
  [string]$Text = "",               # literal text typed as Unicode input (bypasses the input method)
  [string]$Keys = "",               # SendKeys string sent after -Text (shortcuts, {ESC}, {ENTER}...)
  [string]$Out = "",                # capture name (no extension); empty = no capture
  [string]$Crop = "",               # "x,y,w,h" in window pixels: also save <Out>-crop.png
  [string]$CropElement = "",        # UIA element name: also save <Out>-crop.png of its bounds
  [int]$Pad = 8,                    # padding around -CropElement
  [string]$Dir = "$env:TEMP\mono-shots\kit",
  [int]$WaitMs = 700,               # settle time after each step
  [string]$Size = "",               # optional "width,height" in physical pixels
  [int]$ProcessId = 0,
  [switch]$List,
  [switch]$Rects                    # with -List: print each element's window-relative bounds
)
$ErrorActionPreference = "Stop"
# -File passes "a,b" as one string, so the number lists are parsed here.
$SizeList = @($Size -split "," | Where-Object { $_ -ne "" } | ForEach-Object { [int]$_ })
$CropList = @($Crop -split "," | Where-Object { $_ -ne "" } | ForEach-Object { [int]$_ })
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Drawing, System.Windows.Forms
if (-not ("KitWin2" -as [type])) {
Add-Type @"
using System; using System.Runtime.InteropServices;
public class KitWin2 {
  [StructLayout(LayoutKind.Sequential)] public struct R { public int L, T, Ri, B; }
  [StructLayout(LayoutKind.Sequential)] public struct P { public int X, Y; }
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint f);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int cmd);
  [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] public static extern IntPtr WindowFromPoint(P p);
  [DllImport("user32.dll")] public static extern IntPtr GetAncestor(IntPtr h, uint flags);
  [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr h, int x, int y, int w, int ht, bool repaint);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, int x, int y, int d, UIntPtr e);
  [DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint f, UIntPtr e);
  [DllImport("user32.dll")] public static extern bool AttachThreadInput(uint a, uint b, bool attach);
  [DllImport("user32.dll")] public static extern bool BringWindowToTop(IntPtr h);
  [DllImport("kernel32.dll")] public static extern uint GetCurrentThreadId();
  // Foreground rules let a thread that shares input with the foreground thread take over.
  public static void ForceForeground(IntPtr h) {
    uint pid; uint fg = GetWindowThreadProcessId(GetForegroundWindow(), out pid);
    uint me = GetCurrentThreadId();
    if (fg != me) AttachThreadInput(me, fg, true);
    BringWindowToTop(h); SetForegroundWindow(h);
    if (fg != me) AttachThreadInput(me, fg, false);
  }
  [DllImport("imm32.dll")] public static extern IntPtr ImmGetDefaultIMEWnd(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr SendMessage(IntPtr h, uint msg, IntPtr w, IntPtr l);
  [StructLayout(LayoutKind.Sequential)] public struct KI { public ushort Vk, Scan; public uint Flags, Time; public IntPtr Extra; }
  [StructLayout(LayoutKind.Explicit, Size = 40)] public struct IN { [FieldOffset(0)] public uint Type; [FieldOffset(8)] public KI Ki; }
  [DllImport("user32.dll", SetLastError = true)] public static extern uint SendInput(uint n, IN[] inputs, int size);
  // Types text as Unicode packets, which input methods do not compose.
  public static void TypeText(string s) {
    foreach (char ch in s) {
      var down = new IN(); down.Type = 1; down.Ki.Scan = ch; down.Ki.Flags = 0x0004;
      var up = new IN(); up.Type = 1; up.Ki.Scan = ch; up.Ki.Flags = 0x0004 | 0x0002;
      SendInput(2, new IN[] { down, up }, Marshal.SizeOf(typeof(IN)));
      System.Threading.Thread.Sleep(15);
    }
  }
}
"@
}

function Get-DevProcess {
  if ($ProcessId) { return Get-Process -Id $ProcessId }
  $p = Get-Process monocode-gpui -ErrorAction SilentlyContinue |
    Where-Object { $_.MainWindowHandle -ne 0 -and $_.Path -like "*native-dev*" } | Select-Object -First 1
  if (-not $p) { throw "Native Dev is not running (npm run native:dev -- --detach --chat-fixture --visual-fixture)." }
  return $p
}

$proc = Get-DevProcess
$hwnd = $proc.MainWindowHandle
if ($hwnd -eq 0) { throw "Process $($proc.Id) has no main window." }
$root = [System.Windows.Automation.AutomationElement]::FromHandle($hwnd)

function Get-WinRect { $r = New-Object KitWin2+R; [KitWin2]::GetWindowRect($hwnd, [ref]$r) | Out-Null; return $r }

function Get-OwnerPid([IntPtr]$h) { $p = [uint32]0; [KitWin2]::GetWindowThreadProcessId($h, [ref]$p) | Out-Null; return $p }

function Get-AllElements {
  $list = @($root.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition))
  # Popovers and menus may be separate top-level windows of the same process.
  $desk = [System.Windows.Automation.AutomationElement]::RootElement
  $cond = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ProcessIdProperty, $proc.Id)
  foreach ($w in $desk.FindAll([System.Windows.Automation.TreeScope]::Children, $cond)) {
    if ($w.Current.NativeWindowHandle -eq [int]$hwnd) { continue }
    $list += $w
    $list += @($w.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition))
  }
  return $list
}

function Find-Named([string]$pattern) {
  # The app publishes its accessibility tree lazily, so a fresh query can miss elements: retry.
  for ($try = 0; $try -lt 6; $try++) {
    foreach ($e in (Get-AllElements)) { if ($e.Current.Name -like $pattern) { return $e } }
    Start-Sleep -Milliseconds 300
  }
  return $null
}

# A system input method (for example a Chinese IME) would compose SendKeys letters into
# candidates instead of typing them. Close it for the target window before any keys.
function Close-Ime {
  $ime = [KitWin2]::ImmGetDefaultIMEWnd($hwnd)
  # WM_IME_CONTROL (0x283), IMC_SETOPENSTATUS (6), closed (0)
  if ($ime -ne [IntPtr]::Zero) { [KitWin2]::SendMessage($ime, 0x283, [IntPtr]6, [IntPtr]0) | Out-Null }
}

function Ensure-Foreground {
  if ([KitWin2]::IsIconic($hwnd)) { [KitWin2]::ShowWindow($hwnd, 9) | Out-Null }
  for ($i = 0; $i -lt 3; $i++) {
    if ((Get-OwnerPid ([KitWin2]::GetForegroundWindow())) -eq $proc.Id) { return }
    # A bare Alt press lets a background process take the foreground.
    [KitWin2]::keybd_event(0x12, 0, 0, [UIntPtr]::Zero); [KitWin2]::keybd_event(0x12, 0, 2, [UIntPtr]::Zero)
    [KitWin2]::SetForegroundWindow($hwnd) | Out-Null
    if ($i -gt 0) { [KitWin2]::ForceForeground($hwnd) }
    Start-Sleep -Milliseconds 200
  }
  if ((Get-OwnerPid ([KitWin2]::GetForegroundWindow())) -ne $proc.Id) {
    throw "Could not bring process $($proc.Id) to the foreground; refusing to send input."
  }
}

# Resolve "x,y" (window pixels) or a UIA name to a screen point.
function Resolve-Point([string]$spec) {
  if ($spec -match '^\s*(-?\d+)\s*,\s*(-?\d+)\s*$') {
    $r = Get-WinRect
    return @(($r.L + [int]$Matches[1]), ($r.T + [int]$Matches[2]))
  }
  $e = Find-Named $spec
  if (-not $e) { throw "No UIA element named '$spec'. Run with -List to see names." }
  $b = $e.Current.BoundingRectangle
  return @([int]($b.X + $b.Width / 2), [int]($b.Y + $b.Height / 2))
}

function Move-Pointer($pt) {
  Ensure-Foreground
  $p = New-Object KitWin2+P; $p.X = $pt[0]; $p.Y = $pt[1]
  $under = [KitWin2]::GetAncestor([KitWin2]::WindowFromPoint($p), 2)
  if ((Get-OwnerPid $under) -ne $proc.Id) { throw "Point $($pt[0]),$($pt[1]) is over another process's window; refusing." }
  [KitWin2]::SetCursorPos($pt[0], $pt[1]) | Out-Null
  Start-Sleep -Milliseconds 60
  # A small real move so the app sees a mouse-move event at the new spot.
  [KitWin2]::mouse_event(0x0001, 1, 0, 0, [UIntPtr]::Zero); [KitWin2]::mouse_event(0x0001, -1, 0, 0, [UIntPtr]::Zero)
}

function Click-At($pt, [switch]$Right) {
  Move-Pointer $pt
  if ($Right) { $down = 0x0008; $up = 0x0010 } else { $down = 0x0002; $up = 0x0004 }
  [KitWin2]::mouse_event($down, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 40
  [KitWin2]::mouse_event($up, 0, 0, 0, [UIntPtr]::Zero)
}

function Invoke-Element($e) {
  $ip = $null
  if ($e.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$ip)) { $ip.Invoke(); return "invoke" }
  $b = $e.Current.BoundingRectangle
  Click-At @([int]($b.X + $b.Width / 2), [int]($b.Y + $b.Height / 2))
  return "click"
}

function Save-Bitmap($bmp, [string]$name) {
  $path = Join-Path $Dir "$name.png"
  $bmp.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
  Write-Host "saved $path ($($bmp.Width) x $($bmp.Height))"
}

if ($List) {
  $wr = Get-WinRect
  Get-AllElements | ForEach-Object {
    $t = $_.Current.ControlType.ProgrammaticName.Replace("ControlType.", "")
    if ($Rects) {
      $b = $_.Current.BoundingRectangle
      $rect = if ($b.IsEmpty) { "" } else { "[{0},{1} {2}x{3}]" -f [int]($b.X - $wr.L), [int]($b.Y - $wr.T), [int]$b.Width, [int]$b.Height }
      "{0,-22} {1,-24} {2}" -f $t, $rect, $_.Current.Name
    } else { "{0,-28} {1}" -f $t, $_.Current.Name }
  }
  return
}

if ($SizeList.Count -eq 2) {
  $r = Get-WinRect
  [KitWin2]::MoveWindow($hwnd, $r.L, $r.T, $SizeList[0], $SizeList[1], $true) | Out-Null
  Start-Sleep -Milliseconds $WaitMs
}

foreach ($name in $Invoke) {
  $e = Find-Named $name
  if (-not $e) { throw "No UIA element named '$name'. Run with -List to see names." }
  $how = Invoke-Element $e
  Write-Host "$how $($e.Current.Name)"
  Start-Sleep -Milliseconds $WaitMs
}

if ($Focus) {
  $e = Find-Named $Focus
  if (-not $e) { throw "No UIA element named '$Focus'." }
  try { Ensure-Foreground; $e.SetFocus(); Write-Host "focus $($e.Current.Name)" }
  catch { $b = $e.Current.BoundingRectangle; Click-At @([int]($b.X + $b.Width / 2), [int]($b.Y + $b.Height / 2)); Write-Host "focus-click $($e.Current.Name)" }
  Start-Sleep -Milliseconds $WaitMs
}

foreach ($c in $Click) { Click-At (Resolve-Point $c); Write-Host "click $c"; Start-Sleep -Milliseconds $WaitMs }

if ($RightClick) { Click-At (Resolve-Point $RightClick) -Right; Write-Host "right-click $RightClick"; Start-Sleep -Milliseconds $WaitMs }

if ($Hover) { Move-Pointer (Resolve-Point $Hover); Write-Host "hover $Hover"; Start-Sleep -Milliseconds $WaitMs }

if ($Wheel -ne 0) {
  if (-not $Hover) { $r = Get-WinRect; Move-Pointer @([int](($r.L + $r.Ri) / 2), [int](($r.T + $r.B) / 2)) }
  $step = if ($Wheel -gt 0) { 120 } else { -120 }
  for ($i = 0; $i -lt [Math]::Abs($Wheel); $i++) { [KitWin2]::mouse_event(0x0800, 0, 0, $step, [UIntPtr]::Zero); Start-Sleep -Milliseconds 40 }
  Write-Host "wheel $Wheel"; Start-Sleep -Milliseconds $WaitMs
}

if ($Text) {
  Ensure-Foreground; Close-Ime
  [KitWin2]::TypeText($Text)
  Write-Host "text $Text"
  Start-Sleep -Milliseconds $WaitMs
}

if ($Keys) {
  Ensure-Foreground; Close-Ime
  Start-Sleep -Milliseconds 150
  [System.Windows.Forms.SendKeys]::SendWait($Keys)
  Write-Host "keys $Keys"
  Start-Sleep -Milliseconds $WaitMs
}

if ($Out) {
  New-Item -ItemType Directory -Force $Dir | Out-Null
  $r = Get-WinRect
  $w = $r.Ri - $r.L; $h = $r.B - $r.T
  $bmp = New-Object System.Drawing.Bitmap $w, $h
  $g = [System.Drawing.Graphics]::FromImage($bmp); $dc = $g.GetHdc()
  [KitWin2]::PrintWindow($hwnd, $dc, 2) | Out-Null
  $g.ReleaseHdc($dc); $g.Dispose()
  Save-Bitmap $bmp $Out
  $cr = $null
  if ($CropList.Count -eq 4) { $cr = New-Object System.Drawing.Rectangle $CropList[0], $CropList[1], $CropList[2], $CropList[3] }
  elseif ($CropElement) {
    $e = Find-Named $CropElement
    if (-not $e) { throw "No UIA element named '$CropElement'." }
    $b = $e.Current.BoundingRectangle
    $cr = New-Object System.Drawing.Rectangle ([int]($b.X - $r.L - $Pad)), ([int]($b.Y - $r.T - $Pad)), ([int]$b.Width + 2 * $Pad), ([int]$b.Height + 2 * $Pad)
  }
  if ($cr) {
    $cr = [System.Drawing.Rectangle]::Intersect($cr, (New-Object System.Drawing.Rectangle 0, 0, $w, $h))
    $sub = $bmp.Clone($cr, $bmp.PixelFormat)
    Save-Bitmap $sub "$Out-crop"; $sub.Dispose()
  }
  $bmp.Dispose()
}
