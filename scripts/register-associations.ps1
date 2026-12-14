# Регистрирует/удаляет ассоциации видеофайлов для FFPlayer в HKCU (без прав администратора).
#
#   powershell -ExecutionPolicy Bypass -File scripts\register-associations.ps1
#   powershell -ExecutionPolicy Bypass -File scripts\register-associations.ps1 -Unregister
param(
    [switch]$Unregister,
    [string]$Exe = "$PSScriptRoot\..\target\release\ffplayer.exe"
)

$ErrorActionPreference = 'Stop'

if (-not (Test-Path $Exe)) {
    throw "Не найден $Exe — сначала соберите проект (scripts\build.ps1)"
}

$exe = (Resolve-Path $Exe).Path
if ($Unregister) {
    & $exe --unregister
    Write-Host "Ассоциации удалены."
} else {
    & $exe --register
    Write-Host "Ассоциации зарегистрированы для $exe"
    Write-Host "Проверить можно в «Параметры → Приложения → Приложения по умолчанию»."
}
