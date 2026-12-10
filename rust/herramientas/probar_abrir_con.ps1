# Prueba real de «Abrir con → Sumatra Libra»: usa el manejador de Windows
# (IAssocHandler::Invoke) como el menú del Explorador. Ejecutar en PowerShell STA.
# Uso: .\probar_abrir_con.ps1 -Libro "C:\ruta\libro.epub"
param([string]$Libro, [string]$Programa = 'Sumatra Libra')
# Invoca el manejador de «Abrir con» de Windows (IAssocHandler::Invoke), igual que el menú del Explorador.
Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices;
[ComImport, Guid("F04061AC-1659-4a3f-A954-775AA57FC083"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IAssocHandler2 {
  [PreserveSig] int GetName([MarshalAs(UnmanagedType.LPWStr)] out string n);
  [PreserveSig] int GetUIName([MarshalAs(UnmanagedType.LPWStr)] out string n);
  [PreserveSig] int GetIconLocation([MarshalAs(UnmanagedType.LPWStr)] out string p, out int i);
  [PreserveSig] int IsRecommended();
  [PreserveSig] int MakeDefault([MarshalAs(UnmanagedType.LPWStr)] string d);
  [PreserveSig] int Invoke([MarshalAs(UnmanagedType.Interface)] object dataObject);
}
[ComImport, Guid("973810ae-9599-4b88-9e4d-6ee98c9552da"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IEnumAssocHandlers2 { [PreserveSig] int Next(int c, [MarshalAs(UnmanagedType.Interface)] out IAssocHandler2 h, out int f); }
[ComImport, Guid("43826d1e-e718-42ee-bc55-a1e261c37bfe"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IShellItemX { [PreserveSig] int BindToHandler(IntPtr pbc, ref Guid bhid, ref Guid riid, [MarshalAs(UnmanagedType.Interface)] out object ppv); }
public static class AbrirCon {
  [DllImport("shell32.dll", CharSet=CharSet.Unicode)] static extern int SHAssocEnumHandlers(string ext, int filter, out IEnumAssocHandlers2 e);
  [DllImport("shell32.dll", CharSet=CharSet.Unicode, PreserveSig=false)] static extern void SHCreateItemFromParsingName(string path, IntPtr pbc, ref Guid riid, [MarshalAs(UnmanagedType.Interface)] out IShellItemX item);
  public static string Abrir(string ruta, string programa) {
    IEnumAssocHandlers2 e; SHAssocEnumHandlers(System.IO.Path.GetExtension(ruta), 0, out e);
    IAssocHandler2 h; int f;
    while (e.Next(1, out h, out f) == 0 && f == 1) {
      string ui; h.GetUIName(out ui);
      if (ui == programa) {
        Guid iidItem = new Guid("43826d1e-e718-42ee-bc55-a1e261c37bfe"); IShellItemX item;
        SHCreateItemFromParsingName(ruta, IntPtr.Zero, ref iidItem, out item);
        Guid bhid = new Guid("B8C0BD9F-ED24-455c-83E6-D5390C4FE8C4"); Guid iidDo = new Guid("0000010e-0000-0000-C000-000000000046"); object dobj;
        int hr = item.BindToHandler(IntPtr.Zero, ref bhid, ref iidDo, out dobj); if (hr != 0) return "BindToHandler hr=" + hr;
        return "Invoke hr=" + h.Invoke(dobj);
      }
    }
    return "no está en «Abrir con»: " + programa;
  }
}
'@
Add-Type -AssemblyName System.Windows.Forms
[AbrirCon]::Abrir($Libro, $Programa)
# El manejador trabaja de forma asíncrona en este hilo STA: hay que bombear mensajes.
$fin = (Get-Date).AddSeconds(8)
while ((Get-Date) -lt $fin) { [System.Windows.Forms.Application]::DoEvents(); Start-Sleep -Milliseconds 50 }
