<#
.SYNOPSIS
Moves the pointer over everything on the bar of the running app and saves what each hover looks like.

.DESCRIPTION
Finds the pills, the dock and the status group through UI Automation, on every monitor, and
photographs each part at rest, under the pointer and after the pointer leaves. The result is one
enlarged sheet with those three photos side by side. It also names the parts that do not react and
the ones that stay lit. Run it with the continuous bar and again with the islands, and look for
uneven edges and wrong sizes.

The mouse moves for real, so leave it alone until the script ends. The sheet shows the screen:
do not share it.

.PARAMETER Path
The PNG to write.

.PARAMETER Match
Only the parts whose spoken name matches this pattern.

.PARAMETER Zoom
How many times larger the sheet is than the screen. Default: 3.

.EXAMPLE
powershell -ExecutionPolicy Bypass -File scripts\hover-sheet.ps1 -Path hover-bar.png
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)]
    [string]$Path,
    [string]$Match = '.',
    [ValidateRange(1, 8)]
    [int]$Zoom = 3
)

Set-StrictMode -Version 2.0
$ErrorActionPreference = 'Stop'

$AppName = 'refined-windows'
$BarWindowClass = 'RefinedWindows.Pill'
$Margin = 6
$Surroundings = 60
$HoverSettles = 330
$RestSettles = 330
$ColumnGap = 12
$LabelHeight = 18
$VisibleChange = 8
$ReactingShare = 0.03
$StillLitShare = 0.25
$Attempts = 3

Add-Type -AssemblyName System.Drawing, WindowsBase, UIAutomationClient, UIAutomationTypes
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class Pointer {
    [StructLayout(LayoutKind.Sequential)] public struct Spot { public int X; public int Y; }
    [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr value);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] public static extern bool GetCursorPos(out Spot spot);
}
'@
[void][Pointer]::SetProcessDpiAwarenessContext([IntPtr](-4))

function Move-Pointer([int]$X, [int]$Y, [int]$Wait) {
    [void][Pointer]::SetCursorPos($X, $Y)
    Start-Sleep -Milliseconds $Wait
}

function Test-Pointer([int]$X, [int]$Y) {
    $spot = New-Object Pointer+Spot
    [void][Pointer]::GetCursorPos([ref]$spot)
    $spot.X -eq $X -and $spot.Y -eq $Y
}

function Get-Photo($Area) {
    $photo = New-Object Drawing.Bitmap ([int]$Area.Width + 2 * $Margin), ([int]$Area.Height + 2 * $Margin)
    $canvas = [Drawing.Graphics]::FromImage($photo)
    $canvas.CopyFromScreen([int]$Area.Left - $Margin, [int]$Area.Top - $Margin, 0, 0, $photo.Size)
    $canvas.Dispose()
    $photo
}

function Get-Frame($Part) {
    $left = [Math]::Max($Part.Window.Left, $Part.Area.Left - $Surroundings)
    $right = [Math]::Min($Part.Window.Right, $Part.Area.Right + $Surroundings)
    New-Object Windows.Rect $left, $Part.Window.Top, ($right - $left), $Part.Window.Height
}

function Get-ChangedShare($First, $Second, $Frame, $Area) {
    $changed = 0
    $seen = 0
    for ($x = [int]($Area.Left - $Frame.Left) + $Margin; $x -lt [int]($Area.Right - $Frame.Left) + $Margin; $x += 2) {
        for ($y = $Margin; $y -lt $First.Height - $Margin; $y += 2) {
            $one = $First.GetPixel($x, $y)
            $two = $Second.GetPixel($x, $y)
            $seen++
            $difference = [Math]::Abs($one.R - $two.R) + [Math]::Abs($one.G - $two.G) + [Math]::Abs($one.B - $two.B)
            if ($difference -gt $VisibleChange) { $changed++ }
        }
    }
    $changed / [Math]::Max(1, $seen)
}

function Get-BarPart {
    $anything = [Windows.Automation.Condition]::TrueCondition
    $element = [Windows.Automation.AutomationElement]
    $bar = New-Object Windows.Automation.PropertyCondition $element::ClassNameProperty, $BarWindowClass
    foreach ($process in Get-Process $AppName) {
        $own = New-Object Windows.Automation.PropertyCondition $element::ProcessIdProperty, $process.Id
        foreach ($top in $element::RootElement.FindAll('Children', $own)) {
            foreach ($window in $top.FindAll('Subtree', $bar)) {
                $shown = $window.Current.BoundingRectangle
                if ($shown.IsEmpty) { continue }
                $inside = @($window.FindAll('Descendants', $anything))
                if ($inside.Count -eq 0) { $inside = @($window) }
                foreach ($part in $inside) {
                    [pscustomobject]@{ Name = $part.Current.Name; Window = $shown; Area = $part.Current.BoundingRectangle }
                }
            }
        }
    }
}

$parts = @(Get-BarPart | Where-Object Name -Match $Match | Sort-Object { -$_.Window.Left }, { $_.Area.Left })
if ($parts.Count -eq 0) { throw "$AppName is not running, or nothing on its bar matches '$Match'" }

$before = New-Object Pointer+Spot
[void][Pointer]::GetCursorPos([ref]$before)
$rows = try {
    foreach ($part in $parts) {
        $x = [int]($part.Area.Left + $part.Area.Width / 2)
        $y = [int]($part.Area.Top + $part.Area.Height / 2)
        $away = $part.Window.Top - 260
        $frame = Get-Frame $part
        foreach ($attempt in 1..$Attempts) {
            Move-Pointer $x $away $(if ($attempt -eq 1) { 60 } else { $RestSettles })
            $rest = Get-Photo $frame
            Move-Pointer ($x - 2) $y 30
            Move-Pointer $x $y $HoverSettles
            $hover = Get-Photo $frame
            $undisturbed = Test-Pointer $x $y
            Move-Pointer $x $away $RestSettles
            $after = Get-Photo $frame
            if ($undisturbed -and (Test-Pointer $x $away)) { break }
            if ($attempt -eq $Attempts) { Write-Warning "The mouse kept moving: $($part.Name)" }
        }
        if ((Get-ChangedShare $rest $hover $frame $part.Area) -lt $ReactingShare) {
            Write-Warning "Does not react: $($part.Name)"
        }
        if ((Get-ChangedShare $rest $after $frame $part.Area) -gt $StillLitShare) {
            Write-Warning "Stays lit: $($part.Name)"
        }
        [pscustomobject]@{ Name = $part.Name; Photos = $rest, $hover, $after }
    }
} finally {
    [void][Pointer]::SetCursorPos($before.X, $before.Y)
}

$widest = ($rows | ForEach-Object { $_.Photos[0].Width } | Measure-Object -Maximum).Maximum
$height = ($rows | ForEach-Object { $_.Photos[0].Height * $Zoom + $LabelHeight } | Measure-Object -Sum).Sum
$sheet = New-Object Drawing.Bitmap ([int](3 * $widest * $Zoom + 2 * $ColumnGap)), ([int]$height)
$canvas = [Drawing.Graphics]::FromImage($sheet)
$canvas.InterpolationMode = 'NearestNeighbor'
$canvas.PixelOffsetMode = 'Half'
$canvas.Clear([Drawing.Color]::White)
$font = New-Object Drawing.Font 'Segoe UI', 9
$top = 0
foreach ($row in $rows) {
    $canvas.DrawString($row.Name, $font, [Drawing.Brushes]::Black, 0, $top)
    $top += $LabelHeight
    $left = 0
    foreach ($photo in $row.Photos) {
        $canvas.DrawImage($photo, $left, $top, $photo.Width * $Zoom, $photo.Height * $Zoom)
        $left += $widest * $Zoom + $ColumnGap
    }
    $top += $row.Photos[0].Height * $Zoom
}
$target = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Path)
$sheet.Save($target, [Drawing.Imaging.ImageFormat]::Png)
"Saved $($rows.Count) hovers to $target"
