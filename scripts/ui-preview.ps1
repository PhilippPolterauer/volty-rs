#Requires -Version 7.0
[CmdletBinding()]
param(
    [Parameter(Position = 0)]
    [ValidateSet('History', 'Manage', 'Cleanup', 'Settings', 'InvalidSettings', 'About', 'Typography')]
    [string] $View = 'History',
    [ValidateSet('Dark', 'Light', 'System')]
    [string] $Theme = 'Dark',
    [ValidateSet('Egui', 'Gpui')]
    [string] $Renderer = 'Egui',
    [ValidatePattern('^\d+x\d+$')]
    [string] $Size,
    [switch] $Narrow,
    [switch] $Empty,
    [switch] $NoBuild,
    [switch] $Stop,
    [string] $Screenshot,
    [string] $FrameDirectory,
    [ValidateRange(2, 60)]
    [int] $Frames = 10,
    [ValidateSet('Idle', 'ChartHover', 'ChartHold')]
    [string] $FrameMotion = 'Idle'
)

$ErrorActionPreference = 'Stop'
if (-not $IsWindows) { throw 'Volty UI previews require Windows.' }
if ($Narrow -and $Size) { throw 'Choose either -Narrow or -Size.' }
if ($Empty -and $View -eq 'Cleanup') { throw 'The cleanup preview requires sample history.' }
if ($Screenshot -and $FrameDirectory) { throw 'Choose either -Screenshot or -FrameDirectory.' }
if ($FrameDirectory -and $Renderer -eq 'Gpui') { throw 'Framebuffer sequences require the egui preview.' }
if (-not $FrameDirectory -and ($PSBoundParameters.ContainsKey('Frames') -or $PSBoundParameters.ContainsKey('FrameMotion'))) {
    throw 'Frame options require -FrameDirectory.'
}
if ($FrameMotion -ne 'Idle' -and ($Empty -or $View -ne 'History')) {
    throw 'Chart hover requires the History preview with sample data.'
}
if ($Size) {
    $width, $height = $Size.Split('x') | ForEach-Object { [int] $_ }
    if ($width -lt 660 -or $width -gt 3840 -or $height -lt 460 -or $height -gt 2160) {
        throw 'Size must be WIDTHxHEIGHT within 660x460 to 3840x2160.'
    }
}

$workspace = Split-Path -Parent $PSScriptRoot
$target = Join-Path $workspace 'target'
$previewDirectory = Join-Path $target 'ui-preview'
$name = if ($Renderer -eq 'Gpui') { 'volty-gpui-preview' } else { 'volty-ui-preview' }
$executable = Join-Path $previewDirectory "$name.exe"

function Stop-Preview {
    foreach ($preview in Get-Process -Name $name -ErrorAction SilentlyContinue) {
        if ($preview.Path -ine $executable) { continue }
        if (-not $preview.HasExited -and $preview.CloseMainWindow()) {
            [void] $preview.WaitForExit(1800)
        }
        if (-not $preview.HasExited) {
            Stop-Process -InputObject $preview
            if (-not $preview.WaitForExit(3000)) { throw "Preview process $($preview.Id) did not stop." }
        }
    }
}

if ($Stop) {
    Stop-Preview
    return
}

if (-not $NoBuild) {
    $build = [Diagnostics.Stopwatch]::StartNew()
    $features = if ($Renderer -eq 'Gpui') { 'ui-preview,gpui-dashboard' } else { 'ui-preview' }
    & cargo build --manifest-path (Join-Path $workspace 'Cargo.toml') --target-dir $target --profile ui-preview --locked -p volty-tray --features $features
    if ($LASTEXITCODE -ne 0) { throw "Preview build failed with exit code $LASTEXITCODE." }
    Write-Host "Build finished in $($build.Elapsed.TotalSeconds.ToString('0.00')) s."
    Stop-Preview
    New-Item -ItemType Directory -Path $previewDirectory -Force | Out-Null
    Copy-Item -LiteralPath (Join-Path $previewDirectory 'volty.exe') -Destination $executable -Force
} else {
    if (-not (Test-Path -LiteralPath $executable -PathType Leaf)) {
        throw 'Build the preview once before using -NoBuild.'
    }
    Stop-Preview
}

$viewName = $View.ToLowerInvariant()
if ($View -eq 'InvalidSettings') { $viewName = 'invalid-settings' }
if ($Narrow) { $Size = '700x560' }
$arguments = @('ui-preview', $viewName, '--theme', $Theme.ToLowerInvariant(), '--renderer', $Renderer.ToLowerInvariant())
if ($Size) { $arguments += @('--size', $Size) }
if ($Empty) { $arguments += '--empty' }

if ($FrameDirectory) {
    $directory = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($FrameDirectory)
    if (Test-Path -LiteralPath $directory) { throw "Frame output directory already exists: $directory" }
    $motion = switch ($FrameMotion) {
        'ChartHover' { 'chart-hover' }
        'ChartHold' { 'chart-hold' }
        'Idle' { 'idle' }
    }
    $arguments += @('--frame-directory', $directory, '--frames', "$Frames", '--frame-motion', $motion)
    $startInfo = [Diagnostics.ProcessStartInfo]::new($executable)
    $startInfo.RedirectStandardOutput = $true
    $startInfo.RedirectStandardError = $true
    foreach ($argument in $arguments) { $startInfo.ArgumentList.Add($argument) }
    $process = [Diagnostics.Process]::Start($startInfo)
    try {
        $stdout = $process.StandardOutput.ReadToEndAsync()
        $stderr = $process.StandardError.ReadToEndAsync()
        Write-Host "Capturing $Frames $View frames (PID $($process.Id))."
        if (-not $process.WaitForExit(60000)) {
            $process.Kill()
            throw 'Timed out waiting for the frame capture.'
        }
        if ($process.ExitCode -ne 0) {
            throw "Frame capture failed with exit code $($process.ExitCode). $($stderr.GetAwaiter().GetResult().Trim())"
        }
        $output = $stdout.GetAwaiter().GetResult().Trim()
        if ($output) { Write-Host $output }
        $report = Join-Path $directory 'index.html'
        if (-not (Test-Path -LiteralPath $report -PathType Leaf)) { throw 'Frame capture report is missing.' }
        Write-Output $report
    } finally {
        $process.Dispose()
    }
    return
}

$launch = [Diagnostics.Stopwatch]::StartNew()
$process = Start-Process -FilePath $executable -ArgumentList $arguments -WindowStyle Normal -PassThru
Write-Host "Opened $View preview (PID $($process.Id))."
if (-not $Screenshot) { return }

Add-Type -AssemblyName System.Drawing
if (-not ('VoltyUiPreviewCapture' -as [type])) {
    Add-Type @'
using System;
using System.Runtime.InteropServices;

public static class VoltyUiPreviewCapture
{
    [StructLayout(LayoutKind.Sequential)]
    public struct Rect { public int Left, Top, Right, Bottom; }

    [DllImport("user32.dll", SetLastError = true)]
    public static extern bool GetWindowRect(IntPtr window, out Rect bounds);

    [DllImport("user32.dll", SetLastError = true)]
    public static extern bool PrintWindow(IntPtr window, IntPtr dc, uint flags);

    [DllImport("user32.dll")]
    public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
}
'@
}

$caption = if ($View -in @('Settings', 'InvalidSettings')) { ' Settings' } elseif ($View -in @('About', 'Typography')) { " $View" } else { ' Dashboard' }
$titlePrefix = if ($Renderer -eq 'Gpui') { 'Volty GPUI Preview' } else { 'Volty UI Preview' }
$ready = $false
while (-not $ready -and $launch.Elapsed.TotalSeconds -lt 12) {
    $process.Refresh()
    if ($process.HasExited) { throw "Preview exited with code $($process.ExitCode)." }
    $window = $process.MainWindowHandle
    $ready = $window -ne [IntPtr]::Zero -and $process.MainWindowTitle.StartsWith($titlePrefix) -and
        $process.MainWindowTitle.EndsWith($caption)
    if (-not $ready) { Start-Sleep -Milliseconds 30 }
}
if (-not $ready) { throw "Timed out waiting for the $View preview." }
Write-Host "Preview ready in $($launch.Elapsed.TotalMilliseconds.ToString('0')) ms."

$destination = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Screenshot)
$bounds = [VoltyUiPreviewCapture+Rect]::new()
$dpi = [VoltyUiPreviewCapture]::SetThreadDpiAwarenessContext([IntPtr] (-4))
try {
    if (-not [VoltyUiPreviewCapture]::GetWindowRect($window, [ref] $bounds)) {
        throw 'Could not get the preview window bounds.'
    }
} finally {
    if ($dpi -ne [IntPtr]::Zero) { [void] [VoltyUiPreviewCapture]::SetThreadDpiAwarenessContext($dpi) }
}
# Give the compositor time to present the frame that published the ready caption.
Start-Sleep -Milliseconds 50
$bitmap = [Drawing.Bitmap]::new($bounds.Right - $bounds.Left, $bounds.Bottom - $bounds.Top)
try {
    $graphics = [Drawing.Graphics]::FromImage($bitmap)
    try {
        $dc = $graphics.GetHdc()
        try {
            if (-not [VoltyUiPreviewCapture]::PrintWindow($window, $dc, 2)) {
                throw 'Windows could not capture the preview window.'
            }
        } finally {
            $graphics.ReleaseHdc($dc)
        }
    } finally {
        $graphics.Dispose()
    }
    $bitmap.Save($destination, [Drawing.Imaging.ImageFormat]::Png)
} finally {
    $bitmap.Dispose()
}
Write-Output $destination
