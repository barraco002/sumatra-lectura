' Abre el panel "Página" (ancho, alto y márgenes de la hoja) con el Python de calibre, sin mostrar su consola.
' Busca calibre-debug.exe en CALIBRE_DEBUG o en las carpetas de instalacion habituales.
Option Explicit
Dim sh, fso, carpeta, candidatos, c, exe
Set sh = CreateObject("WScript.Shell")
Set fso = CreateObject("Scripting.FileSystemObject")
carpeta = fso.GetParentFolderName(WScript.ScriptFullName)
candidatos = Array(sh.ExpandEnvironmentStrings("%CALIBRE_DEBUG%"), _
    sh.ExpandEnvironmentStrings("%ProgramFiles%\Calibre2\calibre-debug.exe"), _
    sh.ExpandEnvironmentStrings("%ProgramFiles(x86)%\Calibre2\calibre-debug.exe"), _
    sh.ExpandEnvironmentStrings("%LOCALAPPDATA%\Programs\Calibre2\calibre-debug.exe"))
exe = ""
For Each c In candidatos
    If exe = "" And fso.FileExists(c) Then exe = c
Next
If exe = "" Then
    MsgBox "No encuentro calibre-debug.exe. Instala calibre o define la variable CALIBRE_DEBUG con su ruta.", 48, "Página"
    WScript.Quit 1
End If
sh.Run """" & exe & """ -e """ & carpeta & "\pagina.py""", 0, False
