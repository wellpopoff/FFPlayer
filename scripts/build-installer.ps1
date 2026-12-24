# Полная сборка установщика FFPlayer.
#
#   powershell -ExecutionPolicy Bypass -File scripts\build-installer.ps1            # x64
#   powershell -ExecutionPolicy Bypass -File scripts\build-installer.ps1 -Arch x86  # x86
#
# Шаги: релиз плеера → набор файлов (exe + DLL FFmpeg) → zip → встроенный
# в самодостаточный установщик exe.
param(
    [ValidateSet('x64', 'x86')]
    [string]$Arch = 'x64',
    [switch]$SkipFfmpeg
)

$ErrorActionPreference = 'Stop'
$root = Resolve-Path "$PSScriptRoot\.."
Set-Location $root

if (-not $SkipFfmpeg) {
    & powershell -ExecutionPolicy Bypass -File "$PSScriptRoot\fetch-ffmpeg.ps1" -Arch $Arch
}

Write-Host "Собираю плеер ($Arch)…"
if ($Arch -eq 'x86') {
    cargo build --release --target i686-pc-windows-msvc
    $release = Join-Path $root 'target\i686-pc-windows-msvc\release'
    $payloadName = 'payload-x86'
    $setupSuffix = '-x86'
} else {
    cargo build --release
    $release = Join-Path $root 'target\release'
    $payloadName = 'payload'
    $setupSuffix = ''
}
if ($LASTEXITCODE -ne 0) { throw "cargo build завершился с ошибкой" }
$dlls = @('avutil-60.dll', 'avcodec-62.dll', 'avformat-62.dll', 'swscale-9.dll', 'swresample-6.dll')
foreach ($dll in $dlls) {
    if (-not (Test-Path (Join-Path $release $dll))) {
        throw "Не найдена $dll рядом с ffplayer.exe — запустите scripts\fetch-ffmpeg.ps1"
    }
}

$payloadDir = Join-Path $root "dist\$payloadName"
if (Test-Path $payloadDir) { Remove-Item -LiteralPath $payloadDir -Recurse -Force }
New-Item -ItemType Directory -Force -Path $payloadDir | Out-Null

Copy-Item -LiteralPath (Join-Path $release 'ffplayer.exe') -Destination $payloadDir
foreach ($dll in $dlls) { Copy-Item -LiteralPath (Join-Path $release $dll) -Destination $payloadDir }
Copy-Item -LiteralPath (Join-Path $root 'README.md') -Destination $payloadDir -ErrorAction SilentlyContinue

$zipPath = Join-Path $root "dist\$payloadName.zip"
if (Test-Path $zipPath) { Remove-Item -LiteralPath $zipPath -Force }
Write-Host "Упаковываю набор…"
Add-Type -AssemblyName System.IO.Compression.FileSystem
[System.IO.Compression.ZipFile]::CreateFromDirectory($payloadDir, $zipPath, [System.IO.Compression.CompressionLevel]::Optimal, $false)

Write-Host "Собираю установщик ($Arch)…"
if ($Arch -eq 'x86') {
    cargo build --release --target i686-pc-windows-msvc --manifest-path (Join-Path $root 'installer\Cargo.toml')
    $setupExe = Join-Path $root 'installer\target\i686-pc-windows-msvc\release\ffplayer-setup.exe'
} else {
    cargo build --release --manifest-path (Join-Path $root 'installer\Cargo.toml')
    $setupExe = Join-Path $root 'installer\target\release\ffplayer-setup.exe'
}
if ($LASTEXITCODE -ne 0) { throw "сборка установщика завершилась с ошибкой" }

$version = (Select-String -Path (Join-Path $root 'Cargo.toml') -Pattern '^version\s*=\s*"([^"]+)"').Matches[0].Groups[1].Value
$setup = Join-Path $root "dist\FFPlayer-Setup-$version$setupSuffix.exe"
Copy-Item -LiteralPath $setupExe -Destination $setup -Force

$sizeMb = [math]::Round((Get-Item $setup).Length / 1MB, 1)
Write-Host ""
Write-Host "Готово: $setup ($sizeMb МБ)"
Write-Host "Установка:            & `"$setup`""
Write-Host "Тихая установка:      & `"$setup`" /S"
Write-Host "В свою папку:         & `"$setup`" /D=D:\Apps\FFPlayer"
