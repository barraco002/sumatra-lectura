# Medición reproducible de rendimiento de Sumatra Libra (línea base 2.1).
#
# Qué mide, por repetición:
#   arranque_ms        Arranque en frío del exe con el subcomando barato
#                      «ayuda» (imprime el uso y sale solo). NO es el
#                      arranque del daemon residente: mide el coste de crear
#                      el proceso y su inicialización mínima, sin tocar el
#                      mutex del daemon ni lanzar un segundo demonio.
#   cpu_idle_pct       CPU del proceso «sumatra-libra» ya en marcha durante
#                      -IdleSegundos (defecto 30), como % de un núcleo-equivalente
#                      (delta de CPU / segundos / núcleos lógicos × 100). Si no
#                      hay daemon corriendo se anota NA, sin inventar valores.
#   workingset_bytes / handles
#                      WorkingSet64 y HandleCount de ese mismo proceso tras
#                      la muestra; NA si no hay daemon.
#   latencia_media_ms / latencia_max_ms
#                      APROXIMACIÓN de la latencia de clic: media y máximo de
#                      cinco invocaciones seguidas de «libro-de-proceso <pid>»
#                      (pid de SumatraPDF si corre; 0 si no). No es un clic
#                      real del gancho: sirve para comparar antes/después con
#                      el mismo gesto barato de proceso+lógica.
#
# El script nunca mata, relanza ni toca procesos ajenos: solo lee el daemon
# que ya esté en marcha y lanza invocaciones cortas del propio exe que
# terminan ellas solas. La salida va a -DirSalida (fuera del repo).
param(
    [string]$Exe,
    [string]$Salida = 'antes.csv',
    [int]$Repeticiones = 3,
    [string]$DirSalida = 'D:\temp\opencode\sumatra-libra',
    [int]$IdleSegundos = 30
)
$ErrorActionPreference = 'Stop'

if (-not $Exe) {
    $Exe = Join-Path $PSScriptRoot '..\target\release\sumatra-libra.exe'
}
if ([System.IO.Path]::IsPathRooted($Exe)) {
    $rutaExe = [System.IO.Path]::GetFullPath($Exe)
} else {
    $rutaExe = [System.IO.Path]::GetFullPath((Join-Path (Get-Location).Path $Exe))
}
if (-not (Test-Path $rutaExe)) {
    throw "No existe el exe: $rutaExe (compílalo antes con compilar-msvc.ps1 build --release)"
}
if ($Repeticiones -lt 1) { throw "-Repeticiones debe ser >= 1" }
if ($IdleSegundos -lt 0) { throw "-IdleSegundos debe ser >= 0" }

New-Item -ItemType Directory -Force -Path $DirSalida | Out-Null
$rutaCsv = Join-Path $DirSalida ([System.IO.Path]::GetFileName($Salida))

function Formatear([double]$valor) {
    # F2, no N2: sin separador de miles, para que una latencia >= 1000 ms no
    # parta la fila en dos columnas («1,234.56» lleva una coma literal).
    [string]::Format([System.Globalization.CultureInfo]::InvariantCulture, '{0:F2}', $valor)
}

function Medir-Arranque {
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    & $rutaExe ayuda | Out-Null
    $sw.Stop()
    return [math]::Round($sw.Elapsed.TotalMilliseconds)
}

function Medir-DaemonOcioso {
    $proc = Get-Process -Name 'sumatra-libra' -ErrorAction SilentlyContinue | Select-Object -First 1
    if (-not $proc) {
        return [pscustomobject]@{ Cpu = 'NA'; WorkingSet = 'NA'; Handles = 'NA' }
    }
    $id = $proc.Id
    $antes = Get-Process -Id $id -ErrorAction SilentlyContinue
    if (-not $antes) {
        return [pscustomobject]@{ Cpu = 'NA'; WorkingSet = 'NA'; Handles = 'NA' }
    }
    $cpuAntes = $antes.TotalProcessorTime.TotalSeconds
    if ($IdleSegundos -gt 0) { Start-Sleep -Seconds $IdleSegundos }
    $despues = Get-Process -Id $id -ErrorAction SilentlyContinue
    if (-not $despues) {
        return [pscustomobject]@{ Cpu = 'NA'; WorkingSet = 'NA'; Handles = 'NA' }
    }
    if ($IdleSegundos -gt 0) {
        $nucleos = [System.Environment]::ProcessorCount
        if ($nucleos -lt 1) { $nucleos = 1 }
        $cpuPct = ($despues.TotalProcessorTime.TotalSeconds - $cpuAntes) / $IdleSegundos / $nucleos * 100
        $cpuTexto = Formatear $cpuPct
    } else {
        $cpuTexto = 'NA'
    }
    return [pscustomobject]@{
        Cpu        = $cpuTexto
        WorkingSet = $despues.WorkingSet64
        Handles    = $despues.HandleCount
    }
}

function Medir-LatenciaAproximada {
    $sumatra = Get-Process -Name 'SumatraPDF' -ErrorAction SilentlyContinue | Select-Object -First 1
    $pidObjetivo = 0
    if ($sumatra) { $pidObjetivo = $sumatra.Id }
    $tiempos = @()
    for ($i = 0; $i -lt 5; $i++) {
        $sw = [System.Diagnostics.Stopwatch]::StartNew()
        & $rutaExe libro-de-proceso $pidObjetivo | Out-Null
        $sw.Stop()
        $tiempos += $sw.Elapsed.TotalMilliseconds
    }
    $media = ($tiempos | Measure-Object -Average).Average
    $maxima = ($tiempos | Measure-Object -Maximum).Maximum
    return [pscustomobject]@{ Media = Formatear $media; Maxima = Formatear $maxima }
}

# Las filas son objetos y se vuelcan con ConvertTo-Csv: entrecomilla y
# escapa los campos (p. ej. una ruta de exe con comas) en vez de interpolar
# en crudo, donde una coma en cualquier campo desplazaría las columnas.
$filas = @()
for ($rep = 1; $rep -le $Repeticiones; $rep++) {
    $marca = (Get-Date).ToString('yyyy-MM-ddTHH:mm:ss')
    $arranque = Medir-Arranque
    $daemon = Medir-DaemonOcioso
    $latencia = Medir-LatenciaAproximada
    $fila = [pscustomobject][ordered]@{
        timestamp        = $marca
        repeticion       = $rep
        arranque_ms      = $arranque
        cpu_idle_pct     = $daemon.Cpu
        workingset_bytes = $daemon.WorkingSet
        handles          = $daemon.Handles
        latencia_media_ms = $latencia.Media
        latencia_max_ms   = $latencia.Maxima
        exe              = $rutaExe
    }
    $filas += $fila
    Write-Host ($fila | ConvertTo-Csv -NoTypeInformation | Select-Object -Skip 1)
}
$filas | ConvertTo-Csv -NoTypeInformation | Set-Content -Path $rutaCsv -Encoding UTF8
Write-Host "CSV guardado en $rutaCsv"
# Las invocaciones cortas salen con 1 a propósito (p. ej. «libro-de-proceso»
# sin libro reconocido): que eso no se lea como fallo de esta medición.
$global:LASTEXITCODE = 0
