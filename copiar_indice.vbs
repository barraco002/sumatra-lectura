' Lanza copiar_indice.py sin ventana visible.
'   Sin argumentos: abre el selector para elegir un capítulo y copiar su texto.
'   Con --indice: copia solo la lista de títulos.
'   Con --esperar: se queda escuchando Ctrl+Alt+C (una sola instancia).
' El acceso directo «Copiar capítulo» lleva Ctrl+Alt+C y el «Copiar índice» Ctrl+Alt+T.
Dim sh, dir, args, i
Set sh = CreateObject("WScript.Shell")
dir = Left(WScript.ScriptFullName, InStrRev(WScript.ScriptFullName, "\"))
args = ""
For i = 0 To WScript.Arguments.Count - 1
    args = args & " """ & WScript.Arguments(i) & """"
Next
sh.Run "pythonw """ & dir & "copiar_indice.py""" & args, 0, False
