# Makes the pictures in `icons` from the numbers below, which are those of `logo.svg`,
# `icon.svg` and `src/theme.rs` (a test compares them). Run it after a change of the mark:
#   branding\icons.ps1
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
$out = (80, 12), (115, 44), (145, 88), (147, 144)
$in = (80, 69), (100, 86), (110, 114), (112, 144)
$tile, $line, $left, $right, $core = '#141417', '#3A3A41', '#F4F4F6', '#A3A3AC', '#BEE2F6' |
    ForEach-Object { [Drawing.ColorTranslator]::FromHtml($_) }

# Draws eight times as large and makes it smaller, which gives smooth edges.
function New-Icon([int]$size) {
    # A small icon has a larger mark, and more air around its core.
    $small = $size -le 32
    $part, $round, $radius, $middle = if ($small) { 0.84, 28, 19, 124 } else { 0.72, 34.5, 21, 123 }
    $big = $size * 8
    $picture = New-Object Drawing.Bitmap $big, $big
    $draw = [Drawing.Graphics]::FromImage($picture)
    $draw.SmoothingMode = 'AntiAlias'
    $draw.ScaleTransform($big / 160, $big / 160)
    $path = New-Object Drawing.Drawing2D.GraphicsPath
    $wide = 2 * $round
    # Half of the line around the tile, which is one pixel wide in small icons.
    $half = [Math]::Max(1.5, 80 / $size)
    $far = 160 - $half - $wide
    $path.AddArc($half, $half, $wide, $wide, 180, 90)
    $path.AddArc($far, $half, $wide, $wide, 270, 90)
    $path.AddArc($far, $far, $wide, $wide, 0, 90)
    $path.AddArc($half, $far, $wide, $wide, 90, 90)
    $path.CloseFigure()
    $draw.FillPath((New-Object Drawing.SolidBrush $tile), $path)
    $draw.DrawPath((New-Object Drawing.Pen $line, (2 * $half)), $path)
    $draw.TranslateTransform(80, 80)
    $draw.ScaleTransform($part, $part)
    $draw.TranslateTransform(-80, -79)
    # Below both plates, or the tile would shine through where they touch.
    $draw.FillRectangle((New-Object Drawing.SolidBrush $right), 79.5, 14.0, 1.0, 54.0)
    foreach ($side in 1, -1) {
        $o, $i = $out, $in | ForEach-Object {
            , @($_ | ForEach-Object { New-Object Drawing.PointF (80 + $side * ($_[0] - 80)), $_[1] })
        }
        $plate = New-Object Drawing.Drawing2D.GraphicsPath
        $plate.AddBezier($o[0], $o[1], $o[2], $o[3])
        $plate.AddBezier($i[3], $i[2], $i[1], $i[0])
        $plate.CloseFigure()
        $color = if ($side -gt 0) { $right } else { $left }
        $draw.FillPath((New-Object Drawing.SolidBrush $color), $plate)
    }
    $draw.FillEllipse((New-Object Drawing.SolidBrush $core), 80 - $radius, $middle - $radius, 2 * $radius, 2 * $radius)
    $draw.Dispose()
    $end = New-Object Drawing.Bitmap $size, $size
    $draw = [Drawing.Graphics]::FromImage($end)
    $draw.InterpolationMode = 'HighQualityBicubic'
    $draw.PixelOffsetMode = 'HighQuality'
    $edge = New-Object Drawing.Imaging.ImageAttributes
    $edge.SetWrapMode('TileFlipXY')
    $whole = New-Object Drawing.Rectangle 0, 0, $size, $size
    $draw.DrawImage($picture, $whole, 0, 0, $big, $big, 'Pixel', $edge)
    $draw.Dispose()
    $file = New-Object IO.MemoryStream
    $end.Save($file, [Drawing.Imaging.ImageFormat]::Png)
    , $file.ToArray()
}

$folder = Join-Path $PSScriptRoot 'icons'
foreach ($size in 16, 32, 48, 64, 128, 256, 512) {
    [IO.File]::WriteAllBytes("$folder\icon-$size.png", (New-Icon $size))
}
# The program's icon holds every size that Windows asks for, from 100 to 250 %.
$sizes = 16, 20, 24, 32, 40, 48, 64, 96, 128, 256
$pictures = $sizes | ForEach-Object { , (New-Icon $_) }
$file = New-Object IO.MemoryStream
$write = New-Object IO.BinaryWriter $file
$write.Write([uint16]0); $write.Write([uint16]1); $write.Write([uint16]$sizes.Count)
$at = 6 + 16 * $sizes.Count
for ($n = 0; $n -lt $sizes.Count; $n++) {
    $side = [byte]($sizes[$n] % 256)
    $write.Write($side); $write.Write($side); $write.Write([uint16]0)
    $write.Write([uint16]1); $write.Write([uint16]32)
    $write.Write([uint32]$pictures[$n].Length); $write.Write([uint32]$at)
    $at += $pictures[$n].Length
}
foreach ($picture in $pictures) { $write.Write([byte[]]$picture) }
$write.Flush()
[IO.File]::WriteAllBytes("$folder\aegis.ico", $file.ToArray())
