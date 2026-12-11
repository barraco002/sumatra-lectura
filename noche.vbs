' Botón «Noche» de Sumatra: alterna entre el tema de día (el «default» de Sumatra Libra)
' y el tema noche, que también oscurece las páginas. Sumatra lo llama con CmdExec.
Option Explicit
Dim fso, sh, carpeta, ajustes, st, texto, re, m, tema, destino
Set fso = CreateObject("Scripting.FileSystemObject")
Set sh = CreateObject("WScript.Shell")
carpeta = fso.GetParentFolderName(WScript.ScriptFullName)
ajustes = sh.ExpandEnvironmentStrings("%LOCALAPPDATA%") & "\SumatraPDF\SumatraPDF-settings.txt"

texto = ""
If fso.FileExists(ajustes) Then
    Set st = CreateObject("ADODB.Stream")
    st.Type = 2
    st.Charset = "utf-8"
    st.Open
    st.LoadFromFile ajustes
    texto = st.ReadText
    st.Close
End If

Set re = New RegExp
re.Pattern = "^Theme = ([^\r\n]*)"
re.Multiline = True
tema = ""
Set m = re.Execute(texto)
If m.Count > 0 Then tema = Trim(m(0).SubMatches(0))

If tema = "Dark" Then destino = "default" Else destino = "noche"
sh.Run """" & carpeta & "\sumatra-libra.exe"" tema " & destino, 0, False
