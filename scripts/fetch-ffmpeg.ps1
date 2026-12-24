# Скачивает готовые библиотеки FFmpeg (LGPL, shared) и раскладывает DLL
# рядом с плеером. Ничего не собирается из исходников — нужны только DLL.
#
#   powershell -ExecutionPolicy Bypass -File scripts\fetch-ffmpeg.ps1            # x64
#   powershell -ExecutionPolicy Bypass -File scripts\fetch-ffmpeg.ps1 -Arch x86  # x86
#
# Проверенная версия — FFmpeg 8.1 (n8.1), ABI которой зафиксирован в src\ffi.rs.
# x64 — FFmpeg-Builds (win64-lgpl-shared), x86 — defisym/FFmpeg-Builds-Win32 (win32-lgpl-shared).
param(
    [ValidateSet('x64', 'x86')]
    [string]$Arch = 'x64',
    [string]$Url = '',
    [string]$DepsDir = '',
    [string]$CopyTo = ''
)

$ErrorActionPreference = 'Stop'

if (-not $Url) {
    $Url = if ($Arch -eq 'x86') {
        'https://github.com/defisym/FFmpeg-Builds-Win32/releases/download/latest/ffmpeg-n8.1-latest-win32-lgpl-shared-8.1.zip'
    } else {
        'https://github.com/FFmpeg-Builds/FFmpeg-Builds/releases/download/latest/ffmpeg-n8.1-latest-win64-lgpl-shared-8.1.zip'
    }
}
if (-not $DepsDir) {
    $DepsDir = if ($Arch -eq 'x86') { "$PSScriptRoot\..\deps\ffmpeg-x86" } else { "$PSScriptRoot\..\deps\ffmpeg" }
}
if (-not $CopyTo) {
    $CopyTo = if ($Arch -eq 'x86') { "$PSScriptRoot\..\target\i686-pc-windows-msvc\release" } else { "$PSScriptRoot\..\target\release" }
}

$zip = Join-Path $DepsDir 'ffmpeg.zip'
New-Item -ItemType Directory -Force -Path $DepsDir | Out-Null

if (-not (Test-Path $zip)) {
    Write-Host "Скачиваю FFmpeg 8.1 (LGPL shared, $Arch)…"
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
