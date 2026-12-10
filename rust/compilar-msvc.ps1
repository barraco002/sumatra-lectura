# Compila con MSVC sin vcvars64.bat (en esta PC viene vacio) y sin que el `link` de Git/coreutils tape al de MSVC.
# Las rutas de MSVC, el SDK y cargo son las de este equipo: ajustalas al tuyo.
# Uso desde PowerShell: .\compilar-msvc.ps1 test --release   |   .\compilar-msvc.ps1 build --release
param([Parameter(ValueFromRemainingArguments)][string[]]$CargoArgs)
$vc = "D:\dev\BuildTools\VC\Tools\MSVC\14.44.35207"
$sdk = "D:\dev\BuildTools\Windows Kits\10"
$ver = "10.0.26100.0"
$env:Path = "$vc\bin\Hostx64\x64;$sdk\bin\$ver\x64;D:\dev\cargo\bin;" + $env:Path
$env:LIB = "$vc\lib\x64;$sdk\Lib\$ver\um\x64;$sdk\Lib\$ver\ucrt\x64"
$env:INCLUDE = "$vc\include;$sdk\Include\$ver\ucrt;$sdk\Include\$ver\um;$sdk\Include\$ver\shared"
$env:SUMATRA_LIBRA_RC_DIR = "$sdk\bin\$ver\x64"  # rc.exe para winres (el icono del exe)
$env:CARGO_HOME = "D:\dev\cargo"; $env:RUSTUP_HOME = "D:\dev\rustup"
Set-Location $PSScriptRoot
& cargo @CargoArgs 2>&1 | ForEach-Object { "$_" }
exit $LASTEXITCODE
