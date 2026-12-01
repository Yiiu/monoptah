param([long]$Target)
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class W {
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int cx, int cy, uint f);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
}
"@
[W]::SetProcessDPIAware() | Out-Null
$out = Split-Path $MyInvocation.MyCommand.Path
$h = [IntPtr]$Target
$r = New-Object W+RECT
[W]::GetWindowRect($h, [ref]$r) | Out-Null
$w = $r.R - $r.L; $hgt = $r.B - $r.T
"window rect: $($r.L),$($r.T) ${w}x$hgt; target is foreground: $([W]::GetForegroundWindow() -eq $h)"

$form = New-Object System.Windows.Forms.Form
$form.FormBorderStyle = 'None'; $form.ShowInTaskbar = $false; $form.StartPosition = 'Manual'
$form.Bounds = New-Object System.Drawing.Rectangle($r.L, $r.T, $w, $hgt)
$left = New-Object System.Windows.Forms.Panel; $left.Dock = 'Left'; $left.Width = [int]($w / 2)
$form.Controls.Add($left)
$form.Show()
# Put the board directly behind the Monoptah window without activating anything.
$SWP_NOACTIVATE = 0x10; $SWP_NOMOVE = 0x2; $SWP_NOSIZE = 0x1
function Place { [W]::SetWindowPos($form.Handle, $h, 0, 0, 0, 0, $SWP_NOACTIVATE -bor $SWP_NOMOVE -bor $SWP_NOSIZE) | Out-Null }

function Shot($name, $leftColor, $rightColor) {
  $left.BackColor = $leftColor; $form.BackColor = $rightColor
  $form.Refresh(); Place
  for ($i = 0; $i -lt 15; $i++) { [System.Windows.Forms.Application]::DoEvents(); Start-Sleep -Milliseconds 100 }
  $bmp = New-Object System.Drawing.Bitmap($w, $hgt)
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.CopyFromScreen($r.L, $r.T, 0, 0, $bmp.Size)
  $bmp.Save((Join-Path $out "$name.png"), [System.Drawing.Imaging.ImageFormat]::Png)
  # Sample a row of points along the bottom status bar (plain background, no content).
  $y = $hgt - 8
  $cols = foreach ($fx in 0.3, 0.45, 0.55, 0.7, 0.85) { $p = $bmp.GetPixel([int]($w * $fx), $y); "{0:p0}=#{1:x2}{2:x2}{3:x2}" -f $fx, $p.R, $p.G, $p.B }
  "$name  y=$y  " + ($cols -join '  ')
  $g.Dispose(); $bmp.Dispose()
}

Shot "white" ([System.Drawing.Color]::White) ([System.Drawing.Color]::White)
Shot "black" ([System.Drawing.Color]::Black) ([System.Drawing.Color]::Black)
Shot "split" ([System.Drawing.Color]::White) ([System.Drawing.Color]::Black)
$form.Close(); $form.Dispose()
"done"
