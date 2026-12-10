# Prueba en vivo de Ctrl+Alt+T (copiar índice) con Sumatra en primer plano.
# Necesita el daemon y una ventana de Sumatra con un libro abierto.
# Guarda y restaura portapapeles, cursor y ventana.
param()
# Prueba en vivo: clic derecho en una fila del índice de Sumatra → «Copiar capítulo».
# Guarda y restaura portapapeles (texto), cursor y ventana en primer plano.
$ErrorActionPreference = 'Stop'
Add-Type -TypeDefinition @'
using System; using System.Text; using System.Runtime.InteropServices;
public static class P {
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int c);
  [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr FindWindowEx(IntPtr p, IntPtr a, string c, string t);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern IntPtr WindowFromPoint(POINT p);
  [DllImport("user32.dll")] public static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern bool GetCursorPos(out POINT p);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, int x, int y, uint d, UIntPtr e);
  [DllImport("user32.dll")] public static extern void keybd_event(byte k, byte s, uint f, UIntPtr e);
  [DllImport("user32.dll")] public static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern bool GetMenuItemRect(IntPtr h, IntPtr m, uint i, out RECT r);
  [DllImport("user32.dll")] public static extern int GetMenuItemCount(IntPtr m);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int cx, int cy, uint f);
  public static void Arriba(IntPtr h) { SetWindowPos(h, new IntPtr(-1), 0,0,0,0, 0x0013); SetWindowPos(h, new IntPtr(-2), 0,0,0,0, 0x0013); }
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumChildWindows(IntPtr p, EnumProc f, IntPtr l);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
  public static string Clase(IntPtr h) { var s = new StringBuilder(64); GetClassName(h, s, 64); return s.ToString(); }
  public static IntPtr Arbol(IntPtr raiz) {
    IntPtr hallado = IntPtr.Zero;
    EnumChildWindows(raiz, (h, l) => { if (Clase(h) == "SysTreeView32" && IsWindowVisible(h)) { hallado = h; return false; } return true; }, IntPtr.Zero);
    return hallado;
  }
}
'@
[P]::SetProcessDPIAware() | Out-Null
$log = Join-Path $env:LOCALAPPDATA 'SumatraLibra\sumatra-libra.log'
$antesLog = (Get-Content $log).Count
$fg = [P]::GetForegroundWindow()
$clip = Get-Clipboard -Raw -ErrorAction SilentlyContinue
Set-Clipboard -Value 'marcador-previo'
$frame = [P]::FindWindowEx([IntPtr]::Zero, [IntPtr]::Zero, 'SUMATRA_PDF_FRAME', [NullString]::Value)
if ($frame -eq [IntPtr]::Zero) { throw 'no hay ventana de Sumatra' }
try {
  [P]::Arriba($frame)
  # Un clic en la página (no en la barra: ahí están las pestañas) activa Sumatra.
  $r = New-Object P+RECT; [P]::GetWindowRect($frame, [ref]$r) | Out-Null
  $cur = New-Object P+POINT; [P]::GetCursorPos([ref]$cur) | Out-Null
  [P]::SetCursorPos([int](($r.L + $r.R) / 2) + 150, [int](($r.T + $r.B) / 2)) | Out-Null
  [P]::mouse_event(0x0002, 0, 0, 0, [UIntPtr]::Zero); [P]::mouse_event(0x0004, 0, 0, 0, [UIntPtr]::Zero)
  Start-Sleep -Milliseconds 500
  "primer plano es Sumatra: $([P]::GetForegroundWindow() -eq $frame)"
  [P]::keybd_event(0x11, 0, 0, [UIntPtr]::Zero); [P]::keybd_event(0x12, 0, 0, [UIntPtr]::Zero)
  [P]::keybd_event(0x54, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 50; [P]::keybd_event(0x54, 0, 2, [UIntPtr]::Zero)
  [P]::keybd_event(0x12, 0, 2, [UIntPtr]::Zero); [P]::keybd_event(0x11, 0, 2, [UIntPtr]::Zero)
  Start-Sleep -Seconds 3
  "--- log ---"; Get-Content $log -Encoding UTF8 | Select-Object -Skip $antesLog
  "--- portapapeles ---"; Get-Clipboard -Raw
} finally {
  Start-Sleep -Milliseconds 2500
  if ($null -ne $clip) { Set-Clipboard -Value $clip }
  [P]::SetCursorPos($cur.X, $cur.Y) | Out-Null
  [P]::Arriba($fg); [P]::SetForegroundWindow($fg) | Out-Null
  "restaurado"
}
