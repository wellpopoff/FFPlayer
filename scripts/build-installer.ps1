# Полная сборка установщика FFPlayer.
#
#   powershell -ExecutionPolicy Bypass -File scripts\build-installer.ps1
#
# Шаги: релиз плеера → набор файлов (exe + DLL FFmpeg) → zip → встроенный
# в самодостаточный установщик exe.
param(
    [switch]$SkipFfmpeg
)

$ErrorActionPreference = 'Stop'
$root = Resolve-Path "$PSScriptRoot\.."
Set-Location $root

if (-not $SkipFfmpeg) {
    & powershell -ExecutionPolicy Bypass -File "$PSScriptRoot\fetch-ffmpeg.ps1"
}

Write-Host "Собираю плеер…"
cargo build --release
if ($LASTEXITCODE -ne 0) { throw "cargo build завершился с ошибкой" }

$release = Join-Path $root 'target\release'
$dlls = @('avutil-60.dll', 'avcodec-62.dll', 'avformat-62.dll', 'swscale-9.dll', 'swresample-6.dll')
foreach ($dll in $dlls) {
    if (-not (Test-Path (Join-Path $release $dll))) {
        throw "Не найдена $dll рядом с ffplayer.exe — запустите scripts\fetch-ffmpeg.ps1"
    }
}

$payloadDir = Join-Path $root 'dist\payload'
if (Test-Path $payloadDir) { Remove-Item -LiteralPath $payloadDir -Recurse -Force }
New-Item -ItemType Directory -Force -Path $payloadDir | Out-Null

Copy-Item -LiteralPath (Join-Path $release 'ffplayer.exe') -Destination $payloadDir
foreach ($dll in $dlls) { Copy-Item -LiteralPath (Join-Path $release $dll) -Destination $payloadDir }
Copy-Item -LiteralPath (Join-Path $root 'README.md') -Destination $payloadDir -ErrorAction SilentlyContinue

$zipPath = Join-Path $root 'dist\payload.zip'
if (Test-Path $zipPath) { Remove-Item -LiteralPath $zipPath -Force }
Write-Host "Упаковываю набор…"
Add-Type -AssemblyName System.IO.Compression.FileSystem
[System.IO.Compression.ZipFile]::CreateFromDirectory($payloadDir, $zipPath, [System.IO.Compression.CompressionLevel]::Optimal, $false)

Write-Host "Собираю установщик…"
cargo build --release --manifest-path (Join-Path $root 'installer\Cargo.toml')
if ($LASTEXITCODE -ne 0) { throw "сборка установщика завершилась с ошибкой" }

$version = (Select-String -Path (Join-Path $root 'Cargo.toml') -Pattern '^version\s*=\s*"([^"]+)"').Matches[0].Groups[1].Value
$setup = Join-Path $root "dist\FFPlayer-Setup-$version.exe"
Copy-Item -LiteralPath (Join-Path $root 'installer\target\release\ffplayer-setup.exe') -Destination $setup -Force

$sizeMb = [math]::Round((Get-Item $setup).Length / 1MB, 1)
Write-Host ""
Write-Host "Готово: $setup ($sizeMb МБ)"
Write-Host "Установка:            & `"$setup`""
Write-Host "Тихая установка:      & `"$setup`" /S"
Write-Host "В свою папку:         & `"$setup`" /D=D:\Apps\FFPlayer"
