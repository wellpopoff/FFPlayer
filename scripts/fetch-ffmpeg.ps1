# Скачивает готовые библиотеки FFmpeg (LGPL, shared, x64) и раскладывает DLL
# рядом с плеером. Ничего не собирается из исходников — нужны только DLL.
#
#   powershell -ExecutionPolicy Bypass -File scripts\fetch-ffmpeg.ps1
#
# Проверенная версия — FFmpeg 8.1 (n8.1), ABI которой зафиксирован в src\ffi.rs.
param(
    [string]$Url = "https://github.com/FFmpeg-Builds/FFmpeg-Builds/releases/download/latest/ffmpeg-n8.1-latest-win64-lgpl-shared-8.1.zip",
    [string]$DepsDir = "$PSScriptRoot\..\deps\ffmpeg",
    [string]$CopyTo = "$PSScriptRoot\..\target\release"
)

$ErrorActionPreference = 'Stop'

$zip = Join-Path $DepsDir 'ffmpeg.zip'
New-Item -ItemType Directory -Force -Path $DepsDir | Out-Null

if (-not (Test-Path $zip)) {
    Write-Host "Скачиваю FFmpeg 8.1 (LGPL shared)…"
    Invoke-WebRequest -Uri $Url -OutFile $zip -UseBasicParsing
} else {
    Write-Host "Архив уже скачан: $zip"
}

$extract = Join-Path $DepsDir 'sdk'
if (-not (Test-Path $extract)) {
    Write-Host "Распаковываю…"
    Expand-Archive -LiteralPath $zip -DestinationPath $extract -Force
}

$bin = Get-ChildItem -Path $extract -Directory |
    ForEach-Object { Join-Path $_.FullName 'bin' } |
    Where-Object { Test-Path $_ } |
    Select-Object -First 1
if (-not $bin) {
    throw "В архиве не найдена папка bin"
}

$dlls = @(
    'avutil-60.dll',
    'avcodec-62.dll',
    'avformat-62.dll',
    'swscale-9.dll',
    'swresample-6.dll'
)

New-Item -ItemType Directory -Force -Path $CopyTo | Out-Null
foreach ($dll in $dlls) {
    $src = Join-Path $bin $dll
    if (-not (Test-Path $src)) {
        throw "В комплекте FFmpeg нет $dll — версия не подходит плееру (нужна 8.x)"
    }
    Copy-Item -LiteralPath $src -Destination $CopyTo -Force
    Write-Host "  $dll"
}

# include/lib нужны только если вы захотите линковать FFmpeg статически.
Write-Host "Готово. DLL скопированы в $CopyTo"
