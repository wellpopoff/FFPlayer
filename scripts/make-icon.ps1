# Рисует иконку FFPlayer и собирает многоразмерный .ico.
#
#   powershell -ExecutionPolicy Bypass -File scripts\make-icon.ps1
#
# Результат: assets\ffplayer.ico (16, 24, 32, 48, 64, 128, 256)
#            assets\ffplayer-256.png (превью)
#
# Иконка — та же, что рисует tray.rs: тёмный скруглённый квадрат
# с красно-оранжевым треугольником «play».

param(
    [string]$AssetsDir = "$PSScriptRoot\..\assets"
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing

$bgTop = [System.Drawing.Color]::FromArgb(255, 54, 58, 68)
$bgBottom = [System.Drawing.Color]::FromArgb(255, 16, 18, 23)
$playTop = [System.Drawing.Color]::FromArgb(255, 255, 124, 92)
$playBottom = [System.Drawing.Color]::FromArgb(255, 222, 56, 45)

function New-IconBitmap {
    param([int]$S)

    $bmp = New-Object System.Drawing.Bitmap($S, $S, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
    $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
    $g.Clear([System.Drawing.Color]::Transparent)

    $pad = [double]$S * 0.03
    $rect = New-Object System.Drawing.RectangleF(
        [single]$pad, [single]$pad,
        [single]([double]$S - 2 * $pad), [single]([double]$S - 2 * $pad))
    $rad = [double]$S * 0.21
    $d = [single]($rad * 2)

    $path = New-Object System.Drawing.Drawing2D.GraphicsPath
    $path.AddArc($rect.X, $rect.Y, $d, $d, 180, 90)
    $path.AddArc([single]($rect.Right - $d), $rect.Y, $d, $d, 270, 90)
    $path.AddArc([single]($rect.Right - $d), [single]($rect.Bottom - $d), $d, $d, 0, 90)
    $path.AddArc($rect.X, [single]($rect.Bottom - $d), $d, $d, 90, 90)
    $path.CloseFigure()

    $bg = New-Object System.Drawing.Drawing2D.LinearGradientBrush($rect, $bgTop, $bgBottom, [single]90)
    $g.FillPath($bg, $path)

    # Тонкая светлая кромка, чтобы иконка читалась на тёмном фоне.
    $edge = New-Object System.Drawing.Pen([System.Drawing.Color]::FromArgb(46, 255, 255, 255), [single][math]::Max(0.6, $S * 0.012))
    $g.DrawPath($edge, $path)

    # Треугольник «play» с закруглёнными углами.
    $tri = New-Object System.Drawing.Drawing2D.GraphicsPath
    $points = [System.Drawing.PointF[]]@(
        (New-Object System.Drawing.PointF([single]($S * 0.372), [single]($S * 0.252))),
        (New-Object System.Drawing.PointF([single]($S * 0.775), [single]($S * 0.5))),
        (New-Object System.Drawing.PointF([single]($S * 0.372), [single]($S * 0.748)))
    )
    $tri.AddPolygon($points)

    $triBrush = New-Object System.Drawing.Drawing2D.LinearGradientBrush($rect, $playTop, $playBottom, [single]65)
    $g.FillPath($triBrush, $tri)

    $stroke = New-Object System.Drawing.Pen($triBrush, [single][math]::Max(0.9, $S * 0.075))
    $stroke.LineJoin = [System.Drawing.Drawing2D.LineJoin]::Round
    $g.DrawPath($stroke, $tri)

    $g.Dispose()
    return $bmp
}

if (-not (Test-Path $AssetsDir)) {
    New-Item -ItemType Directory -Force -Path $AssetsDir | Out-Null
}

$sizes = @(16, 24, 32, 48, 64, 128, 256)
$pngs = @{}
foreach ($size in $sizes) {
    $bmp = New-IconBitmap $size
    $stream = New-Object System.IO.MemoryStream
    $bmp.Save($stream, [System.Drawing.Imaging.ImageFormat]::Png)
    $pngs[$size] = $stream.ToArray()
    if ($size -eq 256) {
        $bmp.Save((Join-Path $AssetsDir 'ffplayer-256.png'), [System.Drawing.Imaging.ImageFormat]::Png)
    }
    # Отдельные PNG для трея и иконки окна: их встраивает плеер.
    if ($size -eq 32 -or $size -eq 48) {
        $bmp.Save((Join-Path $AssetsDir "ffplayer-$size.png"), [System.Drawing.Imaging.ImageFormat]::Png)
    }
    $bmp.Dispose()
}

# ICO: заголовок + каталог, каждая запись — PNG (поддерживается Windows Vista+).
$icoPath = Join-Path $AssetsDir 'ffplayer.ico'
$fs = [System.IO.File]::Create($icoPath)
$bw = New-Object System.IO.BinaryWriter($fs)

$bw.Write([UInt16]0)          # reserved
$bw.Write([UInt16]1)          # type: icon
$bw.Write([UInt16]$sizes.Count)

$offset = 6 + 16 * $sizes.Count
$entries = @()
foreach ($size in $sizes) {
    $data = $pngs[$size]
    $dim = if ($size -ge 256) { 0 } else { $size }
    $bw.Write([Byte]$dim)     # width
    $bw.Write([Byte]$dim)     # height
    $bw.Write([Byte]0)        # palette
    $bw.Write([Byte]0)        # reserved
    $bw.Write([UInt16]1)      # planes
    $bw.Write([UInt16]32)     # bpp
    $bw.Write([UInt32]$data.Length)
    $bw.Write([UInt32]$offset)
    $entries += ,@($data, $offset)
    $offset += $data.Length
}
foreach ($entry in $entries) {
    $bw.Write([byte[]]$entry[0])
}
$bw.Flush()
$bw.Dispose()
$fs.Dispose()

Write-Host "Иконка: $icoPath"
Write-Host "Превью: $(Join-Path $AssetsDir 'ffplayer-256.png')"
Write-Host ("Размеры: " + ($sizes -join ', '))
