# Mouse, keys and screenshots for queue-desktop.cjs on Windows (SendInput).
# Uses the real pointer: run it on a test machine, not on a desktop in use.
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class Desk {
  [StructLayout(LayoutKind.Sequential)] public struct Rect { public int L, T, R, B; }
  [StructLayout(LayoutKind.Sequential)] public struct Point { public int X, Y; }
  [StructLayout(LayoutKind.Sequential)] struct Mouse { public int dx, dy; public uint data, flags, time; public IntPtr extra; }
  [StructLayout(LayoutKind.Sequential)] struct Key { public ushort vk, scan; public uint flags, time; public IntPtr extra; }
  [StructLayout(LayoutKind.Explicit)] struct Union { [FieldOffset(0)] public Mouse mouse; [FieldOffset(0)] public Key key; }
  [StructLayout(LayoutKind.Sequential)] struct Input { public uint type; public Union u; }
  delegate bool Each(IntPtr w, IntPtr p);
  [DllImport("user32.dll")] static extern uint SendInput(uint n, Input[] i, int size);
  [DllImport("user32.dll")] static extern bool EnumWindows(Each e, IntPtr p);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr w, out uint pid);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr w);
  [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr w, out Rect r);
  [DllImport("user32.dll")] static extern bool ClientToScreen(IntPtr w, ref Point p);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr w);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  public static IntPtr Find(uint pid) {
    IntPtr found = IntPtr.Zero;
    EnumWindows((w, p) => {
      uint owner; GetWindowThreadProcessId(w, out owner);
      Rect r; GetClientRect(w, out r);
      if (owner == pid && IsWindowVisible(w) && r.B > 300) { found = w; return false; }
      return true;
    }, IntPtr.Zero);
    return found;
  }
  // Client area in screen coordinates.
  public static Rect Area(IntPtr w) {
    Rect r; GetClientRect(w, out r); var p = new Point(); ClientToScreen(w, ref p);
    return new Rect { L = p.X, T = p.Y, R = p.X + r.R, B = p.Y + r.B };
  }
  static void Send(Input i) {
    if (SendInput(1, new[] { i }, Marshal.SizeOf(typeof(Input))) != 1) throw new Exception("SendInput was blocked");
    System.Threading.Thread.Sleep(12);
  }
  public static void Button(uint flags) { var i = new Input(); i.u.mouse.flags = flags; Send(i); }
  public static void Press(ushort vk, bool up) { var i = new Input { type = 1 }; i.u.key.vk = vk; i.u.key.flags = up ? 2u : 0u; Send(i); }
  public static void Text(string s) {
    foreach (var c in s) foreach (var up in new uint[] { 0, 2 }) {
      var i = new Input { type = 1 }; i.u.key.scan = c; i.u.key.flags = 4 | up; Send(i);
    }
  }
}
'@
[void][Desk]::SetProcessDPIAware()
$target = 0
function Chord($modifier, $key) {
  [Desk]::Press($modifier, $false); [Desk]::Press($key, $false); [Desk]::Press($key, $true); [Desk]::Press($modifier, $true)
}
function Move-To($rest) {
  $x, $y = $rest.Split(' ') | ForEach-Object { [int]$_ }
  $r = [Desk]::Area([Desk]::Find($target))
  if ($y -lt 0) { $y += $r.B } else { $y += $r.T }
  [void][Desk]::SetCursorPos($r.L + $x - 1, $y); Start-Sleep -Milliseconds 30
  [void][Desk]::SetCursorPos($r.L + $x, $y); Start-Sleep -Milliseconds 60
}
while ($null -ne ($line = [Console]::In.ReadLine())) {
  $command, $rest = $line.Split(' ', 2)
  $ok = $true
  try {
    switch ($command) {
      'pid' { $target = [uint32]$rest }
      'window' { $ok = [Desk]::Find($target) -ne [IntPtr]::Zero }
      'activate' { $ok = [Desk]::SetForegroundWindow([Desk]::Find($target)) }
      'move' { Move-To $rest }
      'click' { Move-To $rest; [Desk]::Button(2); Start-Sleep -Milliseconds 40; [Desk]::Button(4) }
      'type' { [Desk]::Text($rest) }
      'enter' { [Desk]::Press(13, $false); [Desk]::Press(13, $true) }
      'all' { Chord 17 65 }
      'close' { Chord 18 115 }
      'shot' {
        $s = [Desk]::Area([Desk]::Find($target))
        $bitmap = New-Object Drawing.Bitmap ($s.R - $s.L), ($s.B - $s.T)
        [Drawing.Graphics]::FromImage($bitmap).CopyFromScreen($s.L, $s.T, 0, 0, $bitmap.Size)
        $bitmap.Save($rest)
      }
      default { $ok = $false }
    }
  } catch { [Console]::Error.WriteLine($_); $ok = $false }
  [Console]::Out.WriteLine($(if ($ok) { 'ok' } else { 'no' }))
}
