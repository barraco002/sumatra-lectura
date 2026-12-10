param([int]$Fila = 3, [int]$Item = 2, [switch]$SoloVer)
# Prueba en vivo: clic derecho en una fila del índice de Sumatra → «Copiar capítulo».
# Necesita el daemon en marcha y una ventana de Sumatra con el índice visible.
# Uso: .\prueba_menu_en_vivo.ps1 -Fila 1 -Item 2   (Item 2 = «Copiar capítulo»)
#      .\prueba_menu_en_vivo.ps1 -Fila 10 -SoloVer  (lista el menú que sale y lo cierra con Esc)
# Ojo: abrir libros de prueba los deja en el historial de Sumatra; quítalos después.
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
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetMenuString(IntPtr m, uint id, StringBuilder s, int n, uint f);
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
$cur = New-Object P+POINT; [P]::GetCursorPos([ref]$cur) | Out-Null
$clip = Get-Clipboard -Raw -ErrorAction SilentlyContinue
$frame = [P]::FindWindowEx([IntPtr]::Zero, [IntPtr]::Zero, 'SUMATRA_PDF_FRAME', [NullString]::Value)
if ($frame -eq [IntPtr]::Zero) { throw 'no hay ventana de Sumatra' }
$arbol = [P]::Arbol($frame)
if ($arbol -eq [IntPtr]::Zero) { throw 'el índice no está visible' }
$r = New-Object P+RECT; [P]::GetWindowRect($arbol, [ref]$r) | Out-Null
$pt = New-Object P+POINT; $pt.X = $r.L + 80; $pt.Y = $r.T + 10 + 18 * $Fila
try {
  if ([P]::IsIconic($frame)) { [P]::ShowWindow($frame, 9) | Out-Null }
  [P]::Arriba($frame)
  Start-Sleep -Milliseconds 400
  $bajo = [P]::WindowFromPoint($pt)
  if ([P]::Clase($bajo) -ne 'SysTreeView32') { throw "bajo el punto hay $([P]::Clase($bajo)), no el índice" }
  [P]::SetCursorPos($pt.X, $pt.Y) | Out-Null
  [P]::mouse_event(0x0008, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 60
  [P]::mouse_event(0x0010, 0, 0, 0, [UIntPtr]::Zero)
  $menu = [IntPtr]::Zero
  for ($i = 0; $i -lt 50 -and $menu -eq [IntPtr]::Zero; $i++) {
    Start-Sleep -Milliseconds 100
    $m = [P]::FindWindowEx([IntPtr]::Zero, [IntPtr]::Zero, '#32768', [NullString]::Value)
    if ($m -ne [IntPtr]::Zero -and [P]::IsWindowVisible($m)) { $menu = $m }
  }
  if ($menu -eq [IntPtr]::Zero) { throw 'no apareció ningún menú' }
  $hm = [P]::SendMessage($menu, 0x01E1, [IntPtr]::Zero, [IntPtr]::Zero)
  "items en el menú: $([P]::GetMenuItemCount($hm))"
  $textos = for ($k = 0; $k -lt [P]::GetMenuItemCount($hm); $k++) { $sb = New-Object System.Text.StringBuilder 128; [P]::GetMenuString($hm, $k, $sb, 128, 0x400) | Out-Null; $sb.ToString() }
  "textos: " + ($textos -join ' | ')
  if ($SoloVer) {
    [P]::keybd_event(0x1B, 0, 0, [UIntPtr]::Zero); [P]::keybd_event(0x1B, 0, 2, [UIntPtr]::Zero)  # Esc cierra el menú
    Start-Sleep -Milliseconds 400
    "--- log ---"; Get-Content $log -Encoding UTF8 | Select-Object -Skip $antesLog
    return
  }
  $ir = New-Object P+RECT
  if (-not [P]::GetMenuItemRect([IntPtr]::Zero, $hm, $Item, [ref]$ir)) { throw 'no pude medir el ítem' }
  [P]::SetCursorPos([int](($ir.L + $ir.R) / 2), [int](($ir.T + $ir.B) / 2)) | Out-Null
  Start-Sleep -Milliseconds 150
  [P]::mouse_event(0x0002, 0, 0, 0, [UIntPtr]::Zero); [P]::mouse_event(0x0004, 0, 0, 0, [UIntPtr]::Zero)
  $copiado = $false
  for ($i = 0; $i -lt 60 -and -not $copiado; $i++) {
    Start-Sleep -Milliseconds 250
    $nuevo = Get-Content $log | Select-Object -Skip $antesLog
    if ($nuevo -match 'copiado|aviso: No|Algo fall') { $copiado = $true }
  }
  Start-Sleep -Milliseconds 300
  $txt = Get-Clipboard -Raw
  "--- log ---"; Get-Content $log | Select-Object -Skip $antesLog
  "--- portapapeles: $($txt.Length) caracteres; inicio: $($txt.Substring(0, [Math]::Min(80, $txt.Length)) -replace "`r?`n", ' / ')"
} finally {
  Start-Sleep -Milliseconds 2800  # deja cerrar el aviso
  if ($null -ne $clip) { Set-Clipboard -Value $clip }
  [P]::SetCursorPos($cur.X, $cur.Y) | Out-Null
  [P]::Arriba($fg); [P]::SetForegroundWindow($fg) | Out-Null
  "restaurado: portapapeles, cursor y ventana"
}
