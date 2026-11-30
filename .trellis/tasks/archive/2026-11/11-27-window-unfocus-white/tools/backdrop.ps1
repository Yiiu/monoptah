param(
  [long]$Target,
  [ValidateSet('mica', 'mica-alt', 'acrylic-system', 'acrylic')][string]$Mode = 'mica'
)
# Switches a running window's system backdrop for a visual trial.
#   mica / mica-alt: turn off the acrylic accent, extend the frame under the client area,
#                    force dark mode, and ask DWM for DWMSBT_MAINWINDOW (2) / DWMSBT_TABBEDWINDOW (4).
#   acrylic-system:  same, but DWMSBT_TRANSIENTWINDOW (3), the documented Windows 11 acrylic.
#   acrylic:         undo that and restore what GPUI sets for WindowBackgroundAppearance::Blurred.
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class B {
  [StructLayout(LayoutKind.Sequential)] public struct MARGINS { public int L, R, T, Bm; }
  [StructLayout(LayoutKind.Sequential)] public struct ACCENT { public int State, Flags, Gradient, Anim; }
  [StructLayout(LayoutKind.Sequential)] public struct WCAD { public int Attrib; public IntPtr Data; public int Size; }
  [DllImport("dwmapi.dll")] public static extern int DwmSetWindowAttribute(IntPtr h, int attr, ref int v, int size);
  [DllImport("dwmapi.dll")] public static extern int DwmExtendFrameIntoClientArea(IntPtr h, ref MARGINS m);
  [DllImport("user32.dll")] public static extern bool SetWindowCompositionAttribute(IntPtr h, ref WCAD d);
  public static bool Accent(IntPtr h, int state, int flags, int gradient) {
    var a = new ACCENT { State = state, Flags = flags, Gradient = gradient };
    int size = Marshal.SizeOf(a); IntPtr p = Marshal.AllocHGlobal(size);
    try { Marshal.StructureToPtr(a, p, false); var d = new WCAD { Attrib = 0x13, Data = p, Size = size }; return SetWindowCompositionAttribute(h, ref d); }
    finally { Marshal.FreeHGlobal(p); }
  }
}
"@
$h = [IntPtr]$Target
function Hex($hr) { '0x{0:X8}' -f $hr }
if ($Mode -eq 'acrylic') {
  $none = 1; "backdrop none: " + (Hex ([B]::DwmSetWindowAttribute($h, 38, [ref]$none, 4)))
  $m = New-Object B+MARGINS; "frame reset:   " + (Hex ([B]::DwmExtendFrameIntoClientArea($h, [ref]$m)))
  # GPUI Blurred: accent state 4, flags 0, gradient (0,0,0,1).
  "acrylic on:    " + [B]::Accent($h, 4, 0, (1 -shl 24))
} else {
  "acrylic off:   " + [B]::Accent($h, 0, 0, 0)
  $m = New-Object B+MARGINS; $m.L = -1; $m.R = -1; $m.T = -1; $m.Bm = -1
  "frame extend:  " + (Hex ([B]::DwmExtendFrameIntoClientArea($h, [ref]$m)))
  $dark = 1; "dark mode:     " + (Hex ([B]::DwmSetWindowAttribute($h, 20, [ref]$dark, 4)))
  $type = switch ($Mode) { 'mica' { 2 } 'acrylic-system' { 3 } default { 4 } }
  "backdrop $type`:    " + (Hex ([B]::DwmSetWindowAttribute($h, 38, [ref]$type, 4)))
}
