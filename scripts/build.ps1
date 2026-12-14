# Полная сборка релиза: FFmpeg DLL + сборка exe + копирование справочных файлов.
#
#   powershell -ExecutionPolicy Bypass -File scripts\build.ps1
param(
    [switch]$SkipFfmpeg
)

$ErrorActionPreference = 'Stop'
$root = Resolve-Path "$PSScriptRoot\.."
Set-Location $root

if (-not $SkipFfmpeg) {
    & powershell -ExecutionPolicy Bypass -File "$PSScriptRoot\fetch-ffmpeg.ps1"
}

Write-Host "Собираю релиз…"
cargo build --release
if ($LASTEXITCODE -ne 0) { throw "cargo build завершился с ошибкой" }

$out = Join-Path $root 'target\release'
Copy-Item -LiteralPath (Join-Path $root 'README.md') -Destination $out -Force -ErrorAction SilentlyContinue

Write-Host ""
Write-Host "Готово: $out\ffplayer.exe"
Write-Host "Рядом должны лежать DLL FFmpeg (avutil-60, avcodec-62, avformat-62, swscale-9, swresample-6)."
Write-Host "Запуск:   $out\ffplayer.exe film.mkv"
Write-Host "Ассоциации файлов: $out\ffplayer.exe --register   (удалить: --unregister)"
Write-Host "Самопроверка декодера: $out\ffplayer.exe --selftest film.mkv"
