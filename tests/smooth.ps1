# Measures how smoothly a real Aegis window scrolls, and fails if it breaks a limit of D-067.
#   tests\smooth.ps1 -Browser path\to\aegis.exe [-Address https://... | -Only feed|calm|busy]
# Without an address it opens tests\smooth.html, calm, busy and minimized, and an empty page.
# It needs a screen, and nothing in front of the window: Windows slows down what is covered.
param([Parameter(Mandatory)][string]$Browser, [string]$Address, [int]$Load = 4, [int]$Scroll = 5, [string]$Only = '', [string]$Used = '')
$ErrorActionPreference = 'Stop'
$Browser = (Resolve-Path $Browser).Path
Add-Type @"
using System; using System.Runtime.InteropServices;
public static class Screen {
  public struct Point { public int X, Y; }
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr w, uint message, IntPtr a, IntPtr b);
  [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr w, ref Point p);
  [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr w, int x, int y, int width, int height, bool draw);
  [DllImport("user32.dll")] public static extern IntPtr WindowFromPoint(Point p);
  [DllImport("user32.dll")] public static extern IntPtr GetAncestor(IntPtr w, uint which);
  [DllImport("user32.dll")] public static extern bool GetCursorPos(out Point p);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr w, int how);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern IntPtr GetDC(IntPtr w);
  [DllImport("gdi32.dll")] public static extern int GetDeviceCaps(IntPtr screen, int what);
}
"@
[void][Screen]::SetProcessDPIAware()
$beat = 1000 / [Math]::Max(60, [Screen]::GetDeviceCaps([Screen]::GetDC([IntPtr]::Zero), 116))
$folder = Join-Path ([IO.Path]::GetTempPath()) "aegis-smooth-$PID"
$broken = @()

function Get-Share($values, $part) {
    $sorted = @($values | Sort-Object)
    if ($sorted.Count) { [Math]::Round($sorted[[Math]::Min($sorted.Count - 1, [int]($sorted.Count * $part))], 1) } else { 9999 }
}

# The work of Aegis' processes since they started, in seconds.
function Get-Work {
    $all = Get-CimInstance Win32_Process -Filter "Name = '$(Split-Path $Browser -Leaf)'" | Where-Object ExecutablePath -eq $Browser
    ($all | ForEach-Object { ($_.UserModeTime + $_.KernelModeTime) / 1e7 } | Measure-Object -Sum).Sum
}

# What Aegis' processes keep in memory for themselves, in MB.
function Get-Memory {
    $all = Get-CimInstance Win32_Process -Filter "Name = '$(Split-Path $Browser -Leaf)'" | Where-Object ExecutablePath -eq $Browser
    [int](($all | Measure-Object PrivatePageCount -Sum).Sum / 1MB)
}

# Whether the middle and the corners of the window can be seen.
function Test-Seen($Window) {
    foreach ($place in (700, 480), (60, 100), (1440, 100), (60, 900), (1440, 900)) {
        $at = New-Object Screen+Point; $at.X, $at.Y = $place
        [void][Screen]::ClientToScreen($Window, [ref]$at)
        if ([Screen]::GetAncestor([Screen]::WindowFromPoint($at), 2) -ne $Window) { return $false }
    }
    $true
}

# The user can work on this computer meanwhile. What they disturbed does not count.
function Measure-Page([string]$Name, [string]$Page, [string]$Does = 'scroll') {
    foreach ($try in 1..4) {
        $seen = Measure-Once $Name $Page $Does
        if ($seen) { return $seen }
        Write-Host "$Name`: the window was covered, or the mouse was used or not over it. Again."
    }
    throw "$Name`: no quiet moment to measure"
}

function Measure-Once([string]$Name, [string]$Page, [string]$Does) {
    $out = Join-Path $folder "$Name-$(Get-Random)"
    # A new profile each time, or with -Used one that was used before, as at home.
    $own = if ($Used) { $Used } else { "$out\profile" }
    New-Item -ItemType Directory -Force $out, $own | Out-Null
    $before = $env:LOCALAPPDATA, $env:AEGIS_TIMES
    $env:LOCALAPPDATA = $own; $env:AEGIS_TIMES = '1'
    $process = Start-Process $Browser -ArgumentList 'standard', $Page -PassThru -RedirectStandardError "$out\times.txt"
    $env:LOCALAPPDATA, $env:AEGIS_TIMES = $before
    try {
        Start-Sleep -Seconds $Load
        $process.Refresh(); $window = $process.MainWindowHandle
        # Under the real mouse: beside it, Windows says that the mouse has left after each movement.
        $user = New-Object Screen+Point; [void][Screen]::GetCursorPos([ref]$user)
        [void][Screen]::MoveWindow($window, [Math]::Max(40, $user.X - 1400), 20, 1500, 960, $true)
        Start-Sleep -Milliseconds 700
        $mouse = New-Object Screen+Point; $mouse.X = 600; $mouse.Y = 600
        $inside = [IntPtr](($mouse.Y -shl 16) -bor $mouse.X)
        [void][Screen]::ClientToScreen($window, [ref]$mouse)
        $onScreen = [IntPtr](($mouse.Y -shl 16) -bor $mouse.X)
        [void][Screen]::GetCursorPos([ref]$user)
        $quiet = Test-Seen $window
        if ($Does -eq 'mouse' -and [Screen]::GetAncestor([Screen]::WindowFromPoint($user), 2) -ne $window) { $quiet = $false }
        [void][Screen]::PostMessage($window, 0x200, [IntPtr]::Zero, $inside)
        if ($Does -eq 'minimize') { [void][Screen]::ShowWindow($window, 6) }
        Start-Sleep -Milliseconds 300
        $work = Get-Work; $memory = Get-Memory; $from = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds(); $until = (Get-Date).AddSeconds($Scroll); $turn = 0
        while ((Get-Date) -lt $until) {
            # Down and back up again, as a hand does it: a turn of the wheel every 120 ms.
            $way = if ($Does -eq 'feed') { $turn++; -480 } elseif ($turn++ % 40 -lt 26) { -120 } else { 120 }
            if ($Does -in 'scroll', 'feed') { [void][Screen]::PostMessage($window, 0x20A, [IntPtr]($way -shl 16), $onScreen) }
            foreach ($part in 1..8) {
                if ($Does -eq 'mouse') { [void][Screen]::PostMessage($window, 0x200, [IntPtr]::Zero, [IntPtr](($mouse.Y -shl 16) -bor (500 + 20 * $part + $turn % 7))) }
                Start-Sleep -Milliseconds 15
            }
            $now = New-Object Screen+Point; [void][Screen]::GetCursorPos([ref]$now)
            $quiet = $quiet -and $now.X -eq $user.X -and $now.Y -eq $user.Y
        }
        $to = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds(); $work = ((Get-Work) - $work) * 100000 / ($to - $from)
        $after = Get-Memory; $process.Refresh(); $title = $process.MainWindowTitle; $quiet = $quiet -and ($Does -eq 'minimize' -or (Test-Seen $window))
    } finally {
        if (-not $process.HasExited) { [void]$process.CloseMainWindow(); if (-not $process.WaitForExit(8000)) { Stop-Process -Id $process.Id -Force } }
    }
    if (-not $quiet) { return }
    # PICTURE <when> <milliseconds to draw> <milliseconds until it was shown> <1 if the page has another place than in the last one>
    $pictures = @(Get-Content "$out\times.txt" | Where-Object { $_ -match '^PICTURE [\d.]+ [\d.]+ [\d.]+ [01]$' } | ForEach-Object {
            $p = $_.Split(' '); [pscustomobject]@{ At = [double]$p[1]; Draw = [double]$p[2]; Show = [double]$p[3]; Moved = $p[4] -eq '1' }
        } | Where-Object { $_.At -ge $from -and $_.At -le $to })
    $moved = @($pictures | Where-Object Moved)
    $gaps = @(for ($i = 1; $i -lt $moved.Count; $i++) { $moved[$i].At - $moved[$i - 1].At })
    $all = @(for ($i = 1; $i -lt $pictures.Count; $i++) { $pictures[$i].At - $pictures[$i - 1].At })
    [pscustomobject]@{
        Page = $Name; Any99 = Get-Share $all 0.99; Moved = [int]($moved.Count * 1000 / ($to - $from)); Gap = Get-Share $gaps 0.5; Gap95 = Get-Share $gaps 0.95; Gap99 = Get-Share $gaps 0.99
        Draw95 = Get-Share $pictures.Draw 0.95; Work = [int]$work; Title = $title; Pictures = [int]($pictures.Count * 1000 / ($to - $from))
        Memory = $memory; MemoryAfter = $after; Longest = Get-Share $gaps 1
    }
}

function Assert-Limit([string]$What, [double]$Is, [double]$Most) {
    $ok = $Is -le $Most
    "{0} {1}: {2}, at most {3}" -f $(if ($ok) { 'ok    ' } else { 'BROKEN' }), $What, [Math]::Round($Is, 1), [Math]::Round($Most, 1)
    if (-not $ok) { $script:broken += $What }
}

$server = $null
try {
    if ($Address) {
        Measure-Page 'address' $Address 'feed' | Format-List
        return
    }
    $server = [Net.HttpListener]::new(); $port = Get-Random -Minimum 20000 -Maximum 40000
    $server.Prefixes.Add("http://localhost:$port/"); $server.Start()
    $page = [IO.File]::ReadAllBytes("$PSScriptRoot\smooth.html")
    $feed = [IO.File]::ReadAllBytes("$PSScriptRoot\feed.html")
    # Photos as large as those of social networks. Each post has an address of its own.
    Add-Type -AssemblyName System.Drawing
    $pictures = @(foreach ($n in 0..7) {
            $photo = New-Object Drawing.Bitmap 1440, 1080; $draw = [Drawing.Graphics]::FromImage($photo); $chance = New-Object Random $n
            foreach ($i in 1..500) {
                $ink = New-Object Drawing.SolidBrush ([Drawing.Color]::FromArgb(160, $chance.Next(256), $chance.Next(256), $chance.Next(256)))
                $draw.FillEllipse($ink, $chance.Next(-100, 1440), $chance.Next(-100, 1080), $chance.Next(20, 300), $chance.Next(20, 300))
            }
            $file = New-Object IO.MemoryStream; $photo.Save($file, [Drawing.Imaging.ImageFormat]::Jpeg); , $file.ToArray()
        })
    $answers = [PowerShell]::Create().AddScript({
            param($server, $page, $feed, $pictures)
            while ($server.IsListening) {
                try { $asked = $server.GetContext() } catch { return }
                $path = $asked.Request.Url.AbsolutePath
                $asked.Response.ContentType = 'text/html; charset=utf-8'
                $body = if ($path -eq '/still') { [Text.Encoding]::UTF8.GetBytes('<title>still</title><p>Nothing moves here') }
                elseif ($path -eq '/feed') { $feed }
                elseif ($path -match '^/picture/(\d+)') { $asked.Response.ContentType = 'image/jpeg'; $pictures[[int]$Matches[1] % $pictures.Count] }
                else { $page }
                $asked.Response.OutputStream.Write($body, 0, $body.Length); $asked.Response.Close()
            }
        }).AddArgument($server).AddArgument($page).AddArgument($feed).AddArgument($pictures)
    [void]$answers.BeginInvoke()
    if ($Only -in '', 'feed') {
        # A page that never ends. Its pictures must not stay in the memory (D-072).
        $seen = Measure-Page 'feed' "http://localhost:$port/feed" 'feed'; $seen | Format-List
        Assert-Limit 'feed: 95 of 100 pictures come within (ms)' $seen.Gap95 (2.5 * $beat)
        Assert-Limit 'feed: 99 of 100 pictures come within (ms)' $seen.Gap99 (4 * $beat)
        Assert-Limit 'feed: memory after scrolling (MB)' $seen.MemoryAfter 500
    }
    foreach ($name in 'calm', 'busy' | Where-Object { $Only -in '', $_ }) {
        $seen = Measure-Page $name "http://localhost:$port/?$name"; $seen | Format-List
        Assert-Limit "$name`: 95 of 100 pictures come within (ms)" $seen.Gap95 (2.5 * $beat)
        Assert-Limit "$name`: 99 of 100 pictures come within (ms)" $seen.Gap99 (4 * $beat)
        Assert-Limit "$name`: drawing a picture takes (ms)" $seen.Draw95 5
    }
    if ($Only) { if ($broken) { throw "$($broken.Count) limits are broken" }; return }
    # A page where nothing moves, first alone, then with the mouse over it.
    $seen = Measure-Page 'still' "http://localhost:$port/still" 'nothing'; $seen | Format-List
    Assert-Limit 'still: work of one processor core (%)' $seen.Work 1
    $seen = Measure-Page 'mouse' "http://localhost:$port/still" 'mouse'; $seen | Format-List
    Assert-Limit 'mouse: pictures in a second' $seen.Pictures 5
    # A page that always moves, in a minimized window.
    $seen = Measure-Page 'minimized' "http://localhost:$port/?calm" 'minimize'; $seen | Format-List
    Assert-Limit 'minimized: pictures in a second' $seen.Pictures 1
    Assert-Limit 'minimized: work of one processor core (%)' $seen.Work 2
    if ($broken) { throw "$($broken.Count) limits are broken" }
} finally {
    if ($server) { $server.Close() }
    if (Test-Path $folder) { Remove-Item $folder -Recurse -Force -ErrorAction SilentlyContinue }
}
