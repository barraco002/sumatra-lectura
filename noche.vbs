' Boton "Noche" de Sumatra: alterna entre tu tema de dia y tu tema oscuro, que tambien oscurece las paginas.
' Sumatra lo llama con CmdExec. Cual esta puesto lo decide sumatra-libra.exe, que conoce los dos.
Option Explicit
Dim fso, sh, carpeta
Set fso = CreateObject("Scripting.FileSystemObject")
Set sh = CreateObject("WScript.Shell")
carpeta = fso.GetParentFolderName(WScript.ScriptFullName)
sh.Run """" & carpeta & "\sumatra-libra.exe"" tema alternar", 0, False
