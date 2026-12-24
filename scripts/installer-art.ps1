# Draws the pictures of the installer into a folder, once per scale of the screen.
# The keyboard is the one of the window, so nothing here is drawn twice.
param([Parameter(Mandatory)][string]$Out)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
New-Item -ItemType Directory -Force $Out | Out-Null

# The dark look of the app, see `stage` in crates/hub-ui/src/theme.rs. installer\window.iss has them too.
$ground = '#1B1516'; $ink = '#FF9C8C'; $box = '#2C2020'; $fill = '#3A2523'; $unlit = '#4A302D'; $lit = '#FFBDB2'
$wave = '#FF3D8B', '#FF7A1A', '#FFC400', '#FF7A1A', '#FF3D8B'
$svg = Get-Content (Join-Path $PSScriptRoot '..\crates\hub-ui\assets\art-keyboard-lines.svg') -Raw
$keys = [regex]::Matches($svg, '<rect fill="#000" fill-opacity=".45" stroke="none" ([^>]*)/>') | ForEach-Object {
    , ([regex]::Matches($_.Groups[1].Value, '"([\d.]+)"') | ForEach-Object { [float]::Parse($_.Groups[1].Value, [cultureinfo]::InvariantCulture) })
}
if (-not $keys) { throw 'the drawing of the keyboard has no keys' }

function Color($hex, $alpha = 255) { [Drawing.Color]::FromArgb($alpha, [Drawing.ColorTranslator]::FromHtml($hex)) }

function Outline($x, $y, $w, $h, $r) {
    $path = New-Object Drawing.Drawing2D.GraphicsPath
    $d = 2 * $r
    $path.AddArc($x, $y, $d, $d, 180, 90)
    $path.AddArc($x + $w - $d, $y, $d, $d, 270, 90)
    $path.AddArc($x + $w - $d, $y + $h - $d, $d, $d, 0, 90)
    $path.AddArc($x, $y + $h - $d, $d, $d, 90, 90)
    $path.CloseFigure()
    , $path
}

# `draw` works in the units of installer\window.iss.
function Picture($name, $w, $h, $scale, [scriptblock]$draw) {
    $bitmap = New-Object Drawing.Bitmap ([int]($w * $scale)), ([int]($h * $scale)), ([Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [Drawing.Graphics]::FromImage($bitmap)
    $g.SmoothingMode = 'AntiAlias'
    $g.PixelOffsetMode = 'HighQuality'
    $g.ScaleTransform($scale, $scale)
    & $draw $g
    $g.Dispose()
    $bitmap.Save((Join-Path $Out "$([int]($scale * 100))-$name.png"), [Drawing.Imaging.ImageFormat]::Png)
    $bitmap.Dispose()
}

# From one color to the next, from left to right.
function Ramp($g, $colors, $x, $w, $h) {
    # A little wider, because GDI+ begins again at the edges.
    $brush = New-Object Drawing.Drawing2D.LinearGradientBrush (New-Object Drawing.RectangleF ($x - 1), 0, ($w + 2), $h), $colors[0], $colors[-1], 0.0
    $blend = New-Object Drawing.Drawing2D.ColorBlend $colors.Count
    $blend.Colors = $colors
    $blend.Positions = [float[]](0..($colors.Count - 1) | ForEach-Object { $_ / ($colors.Count - 1) })
    $brush.InterpolationColors = $blend
    $g.FillRectangle($brush, [float]$x, 0, [float]$w, [float]$h)
}

function Solid($hex) { New-Object Drawing.SolidBrush (Color $hex) }

$wide = 640; $tall = 236; $soft = 160 # not $w and $h, which are other values inside of Picture
foreach ($scale in 1, 1.25, 1.5, 1.75, 2, 2.5, 3) {
    # The light behind the keys. It repeats after 640 units.
    Picture 'light' (2 * $wide) $tall $scale { param($g)
        foreach ($i in 0, 1) { Ramp $g ($wave | ForEach-Object { Color $_ }) ($i * $wide) $wide $tall }
    }
    # What hides the light before and behind the lit part.
    Picture 'before' ($wide + $soft) $tall $scale { param($g)
        $g.FillRectangle((Solid $unlit), 0, 0, $wide + 1, $tall)
        Ramp $g @((Color $unlit), (Color $unlit 0)) $wide $soft $tall
    }
    Picture 'after' ($wide + $soft) $tall $scale { param($g)
        $g.FillRectangle((Solid $unlit), $soft - 1, 0, $wide + 1, $tall)
        Ramp $g @((Color $unlit 0), (Color $unlit)) 0 $soft $tall
    }
    # The keyboard with holes for its keys, on the color of the window. Its lower edge is cut.
    Picture 'keyboard' $wide $tall $scale { param($g)
        $g.Clear((Color $ground))
        $case = Outline 1 1 ($wide - 2) 262 18
        $g.FillPath((Solid $box), $case)
        $g.DrawPath((New-Object Drawing.Pen (Color $ink), 2), $case)
        $g.CompositingMode = 'SourceCopy'
        $holes = New-Object Drawing.Drawing2D.GraphicsPath
        foreach ($key in $keys) { $holes.AddPath((Outline (2 * $key[0]) (2 * $key[1]) (2 * $key[2]) (2 * $key[3]) (2 * $key[4])), $false) }
        # Cleared first and then drawn around the holes, so that the edges of the keys are smooth.
        $region = New-Object Drawing.Drawing2D.GraphicsPath
        $region.AddRectangle((New-Object Drawing.RectangleF 12, 12, ($wide - 24), ($tall - 12)))
        $g.FillPath((New-Object Drawing.SolidBrush ([Drawing.Color]::Transparent)), $region)
        $g.CompositingMode = 'SourceOver'
        $region.AddPath($holes, $false)
        $g.FillPath((Solid $box), $region)
    }
    foreach ($button in @('main', $ink, 176), @('main-hover', $lit, 176), @('side', $fill, 128), @('side-hover', $unlit, 128)) {
        Picture $button[0] $button[2] 44 $scale { param($g) $g.FillPath((Solid $button[1]), (Outline 0 0 $button[2] 44 12)) }
    }
    Picture 'folder' 504 44 $scale { param($g) $g.FillPath((Solid $box), (Outline 0 0 504 44 12)) }
    Picture 'off' 20 20 $scale { param($g)
        $g.DrawPath((New-Object Drawing.Pen (Color $ink), 1.5), (Outline 1 1 18 18 5))
    }
    Picture 'on' 20 20 $scale { param($g)
        $g.FillPath((Solid $ink), (Outline 0 0 20 20 6))
        $pen = New-Object Drawing.Pen (Color $ground), 2.4
        $pen.StartCap = $pen.EndCap = 'Round'; $pen.LineJoin = 'Round'
        $g.DrawLines($pen, [Drawing.PointF[]]@((New-Object Drawing.PointF 5.5, 10.5), (New-Object Drawing.PointF 8.8, 13.8), (New-Object Drawing.PointF 14.5, 6.8)))
    }
}
