param([string]$Libro, [string]$Programa = 'Sumatra Libra')
# Prueba de interfaz real: Explorador → clic derecho sobre el libro → «Abrir con» → $Programa.
# Abre su propia ventana del Explorador y la cierra al terminar; devuelve cursor y foco.
# Uso: .\probar_abrir_con_explorador.ps1 -Libro "C:\ruta\libro.epub"
# Ojo: el libro queda en el historial de Sumatra; quítalo después.
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
Add-Type -TypeDefinition @'
using System; using System.Text; using System.Collections.Generic; using System.Runtime.InteropServices;
public static class X {
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern bool GetCursorPos(out POINT p);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, int x, int y, uint d, UIntPtr e);
  [DllImport("user32.dll")] public static extern void keybd_event(byte k, byte s, uint f, UIntPtr e);
  [DllImport("user32.dll")] public static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern int GetMenuItemCount(IntPtr m);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetMenuString(IntPtr m, uint id, StringBuilder s, int n, uint f);
  [DllImport("user32.dll")] public static extern bool GetMenuItemRect(IntPtr h, IntPtr m, uint i, out RECT r);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int cx, int cy, uint f);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint p);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc f, IntPtr l);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
  public static List<IntPtr> DeClase(string clase) { var r = new List<IntPtr>(); EnumWindows((h, l) => { var c = new StringBuilder(64); GetClassName(h, c, 64); if (c.ToString() == clase && IsWindowVisible(h)) r.Add(h); return true; }, IntPtr.Zero); return r; }
  public static string Titulo(IntPtr h) { var t = new StringBuilder(256); GetWindowText(h, t, 256); return t.ToString(); }
  public static void Arriba(IntPtr h) { SetWindowPos(h, new IntPtr(-1), 0,0,0,0, 0x0013); SetWindowPos(h, new IntPtr(-2), 0,0,0,0, 0x0013); }
  public static List<string> Items(IntPtr hm) { var r = new List<string>(); int n = GetMenuItemCount(hm); for (int i = 0; i < n; i++) { var s = new StringBuilder(256); GetMenuString(hm, (uint)i, s, 256, 0x400); r.Add(s.ToString().Replace("&", "")); } return r; }
}
'@
[X]::SetProcessDPIAware() | Out-Null
function Clic($x, $y, [switch]$Derecho) { [X]::SetCursorPos($x, $y) | Out-Null; Start-Sleep -Milliseconds 120; if ($Derecho) { [X]::mouse_event(8,0,0,0,[UIntPtr]::Zero); [X]::mouse_event(16,0,0,0,[UIntPtr]::Zero) } else { [X]::mouse_event(2,0,0,0,[UIntPtr]::Zero); [X]::mouse_event(4,0,0,0,[UIntPtr]::Zero) } }
function Menus { [X]::DeClase('#32768') }

$fg = [X]::GetForegroundWindow(); $cur = New-Object X+POINT; [X]::GetCursorPos([ref]$cur) | Out-Null
$antes = [X]::DeClase('CabinetWClass')
Start-Process explorer.exe -ArgumentList "/select,`"$Libro`""
$ventana = [IntPtr]::Zero
for ($i = 0; $i -lt 50 -and $ventana -eq [IntPtr]::Zero; $i++) { Start-Sleep -Milliseconds 200; $ventana = [X]::DeClase('CabinetWClass') | ? { -not $antes.Contains($_) } | Select -First 1; if (-not $ventana) { $ventana = [IntPtr]::Zero } }
if ($ventana -eq [IntPtr]::Zero) { throw 'no se abrió la ventana del Explorador' }
try {
  Start-Sleep -Milliseconds 1500
  "ventana del Explorador: $([X]::Titulo($ventana))"
  [X]::Arriba($ventana)
  $raiz = [Windows.Automation.AutomationElement]::FromHandle($ventana)
  $cond = New-Object Windows.Automation.PropertyCondition([Windows.Automation.AutomationElement]::NameProperty, (Split-Path $Libro -Leaf))
  $item = $null
  for ($i = 0; $i -lt 20 -and -not $item; $i++) { $item = $raiz.FindFirst([Windows.Automation.TreeScope]::Descendants, $cond); if (-not $item) { Start-Sleep -Milliseconds 250 } }
  if (-not $item) { throw 'no encuentro el libro en la ventana' }
  $r = $item.Current.BoundingRectangle
  Clic ([int]($r.X + 30)) ([int]($r.Y + $r.Height / 2)) -Derecho
  $m1 = [IntPtr]::Zero
  for ($i = 0; $i -lt 30 -and $m1 -eq [IntPtr]::Zero; $i++) { Start-Sleep -Milliseconds 150; $m1 = Menus | Select -First 1; if (-not $m1) { $m1 = [IntPtr]::Zero } }
  if ($m1 -eq [IntPtr]::Zero) { throw 'no salió el menú contextual' }
  Start-Sleep -Milliseconds 400
  $hm1 = [X]::SendMessage($m1, 0x01E1, [IntPtr]::Zero, [IntPtr]::Zero)
  $items1 = [X]::Items($hm1)
  $k = [array]::FindIndex([string[]]$items1, [Predicate[string]]{ param($t) $t -like 'Abrir con*' })
  if ($k -lt 0) { throw "no hay «Abrir con» en el menú: $($items1 -join ' | ')" }
  $ir = New-Object X+RECT; [X]::GetMenuItemRect([IntPtr]::Zero, $hm1, $k, [ref]$ir) | Out-Null
  Clic ([int](($ir.L + $ir.R) / 2)) ([int](($ir.T + $ir.B) / 2))
  $m2 = [IntPtr]::Zero
  for ($i = 0; $i -lt 30 -and $m2 -eq [IntPtr]::Zero; $i++) { Start-Sleep -Milliseconds 200; $m2 = Menus | ? { $_ -ne $m1 } | Select -First 1; if (-not $m2) { $m2 = [IntPtr]::Zero } }
  if ($m2 -eq [IntPtr]::Zero) { throw 'no se abrió el submenú «Abrir con»' }
  Start-Sleep -Milliseconds 600
  $hm2 = [X]::SendMessage($m2, 0x01E1, [IntPtr]::Zero, [IntPtr]::Zero)
  $items2 = [X]::Items($hm2)
  "submenú «Abrir con»: $($items2 -join ' | ')"
  $j = [array]::FindIndex([string[]]$items2, [Predicate[string]]{ param($t) $t -eq $Programa })
  if ($j -lt 0) { throw "«$Programa» no está en «Abrir con»" }
  [X]::GetMenuItemRect([IntPtr]::Zero, $hm2, $j, [ref]$ir) | Out-Null
  Clic ([int](($ir.L + $ir.R) / 2)) ([int](($ir.T + $ir.B) / 2))
  $abierto = $null
  for ($i = 0; $i -lt 40 -and -not $abierto; $i++) { Start-Sleep -Milliseconds 250; $abierto = Get-CimInstance Win32_Process -Filter "Name='SumatraLibra.exe'" }
  if ($abierto) { "abierto por «Abrir con»: $($abierto.CommandLine)"; Start-Sleep 2; (Get-Process -Id $abierto.ProcessId).MainWindowTitle } else { 'NO se abrió Sumatra Libra' }
} finally {
  foreach ($m in Menus) { [X]::keybd_event(0x1B,0,0,[UIntPtr]::Zero); [X]::keybd_event(0x1B,0,2,[UIntPtr]::Zero); Start-Sleep -Milliseconds 100 }
  [X]::PostMessage($ventana, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null   # WM_CLOSE a MI ventana del Explorador
  [X]::SetCursorPos($cur.X, $cur.Y) | Out-Null
  [X]::Arriba($fg); [X]::SetForegroundWindow($fg) | Out-Null
}
