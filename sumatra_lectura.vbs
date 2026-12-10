' Abre "Sumatra Lectura": la copia de SumatraPDF con el tema de lectura que crea "tema_sumatra.py --aparte".
' Antes la pone al dia si el Sumatra instalado es mas nuevo (si la copia esta abierta, lo deja para la proxima).
' Los archivos que reciba (por ejemplo, arrastrados sobre el acceso) se abren en la copia.
Option Explicit
Dim sh, fso, carpeta, copia, origen, instalado, args, i
Set sh = CreateObject("WScript.Shell")
Set fso = CreateObject("Scripting.FileSystemObject")
carpeta = fso.GetParentFolderName(WScript.ScriptFullName) & "\sumatra"
copia = carpeta & "\SumatraPDF.exe"

If Not fso.FileExists(copia) Or Not fso.FileExists(carpeta & "\SumatraPDF-settings.txt") Then
    MsgBox "No encuentro la copia de Sumatra Lectura en " & carpeta & "." & vbCrLf & vbCrLf & _
        "Vuelve a crearla desde la carpeta del kit con:" & vbCrLf & _
        "calibre-debug -e tema_sumatra.py -- --aparte", 48, "Sumatra Lectura"
    WScript.Quit 1
End If

' Version "a.b.c.d" mayor que otra. Una copia sin version legible se reemplaza.
Function MasNueva(a, b)
    Dim x, y, k
    MasNueva = False
    If a = "" Then Exit Function
    If b = "" Then MasNueva = True : Exit Function
    x = Split(a, ".") : y = Split(b, ".")
    For k = 0 To 3
        If k > UBound(x) Or k > UBound(y) Then Exit Function
        If CLng(x(k)) > CLng(y(k)) Then MasNueva = True : Exit Function
        If CLng(x(k)) < CLng(y(k)) Then Exit Function
    Next
End Function

origen = carpeta & "\origen.txt"
If fso.FileExists(origen) Then
    instalado = Trim(fso.OpenTextFile(origen, 1, False, -1).ReadAll)
    If instalado <> "" And fso.FileExists(instalado) Then
        If MasNueva(fso.GetFileVersion(instalado), fso.GetFileVersion(copia)) Then
            On Error Resume Next
            fso.CopyFile instalado, copia, True
            On Error GoTo 0
        End If
    End If
End If

args = ""
For i = 0 To WScript.Arguments.Count - 1
    args = args & " """ & WScript.Arguments(i) & """"
Next
sh.Run """" & copia & """" & args, 1, False
