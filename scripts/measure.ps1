<#
.SYNOPSIS
Measures memory, GPU memory, CPU and context switches of the running Refined Windows app.

.DESCRIPTION
Reads the same values as the Process, Thread and GPU Process Memory performance counters
through their WMI classes, which keep English names on every Windows display language.
Context switches are summed over the app's threads, and threads that exit during the
measurement are not counted.

.PARAMETER Seconds
How long to average CPU and context switches over. Default: 300.

.EXAMPLE
powershell -ExecutionPolicy Bypass -File scripts\measure.ps1 -Seconds 60
#>
[CmdletBinding()]
param(
    [ValidateRange(1, 86400)]
    [int]$Seconds = 300
)

Set-StrictMode -Version 2.0
$ErrorActionPreference = 'Stop'

$AppName = 'refined-windows'
$CodexName = 'codex.exe'
$TimingsPath = Join-Path $env:LOCALAPPDATA 'Refined Windows\timings.log'
$Invariant = [Globalization.CultureInfo]::InvariantCulture
$CounterWrap = 4294967296.0

function Format-Number([double]$Value, [string]$Format) {
    $Value.ToString($Format, $Invariant)
}

function Format-MiB([double]$Bytes) {
    (Format-Number ($Bytes / 1MB) 'N1') + ' MiB'
}

function Write-Row([string]$Label, [string]$Value) {
    Write-Output ('  {0,-24}{1}' -f ($Label + ':'), $Value)
}

function Get-ThreadSwitchCounts([int]$ProcessId) {
    $counts = @{}
    Get-CimInstance -ClassName Win32_PerfRawData_PerfProc_Thread -Filter "IDProcess = $ProcessId" |
        ForEach-Object { $counts[[int]$_.IDThread] = [double]$_.ContextSwitchesPerSec }
    $counts
}

function Get-SwitchesSince([hashtable]$Before, [hashtable]$After) {
    $total = 0.0
    foreach ($threadId in $After.Keys) {
        $delta = $After[$threadId]
        if ($Before.ContainsKey($threadId)) {
            $delta -= $Before[$threadId]
            if ($delta -lt 0) { $delta += $CounterWrap }
        }
        $total += $delta
    }
    $total
}

function Get-GpuMemory([int]$ProcessId) {
    try {
        $instances = @(Get-CimInstance -ClassName Win32_PerfFormattedData_GPUPerformanceCounters_GPUProcessMemory |
            Where-Object { $_.Name -like "pid_$($ProcessId)_*" })
    } catch {
        return $null
    }
    $dedicated = 0.0
    $shared = 0.0
    foreach ($instance in $instances) {
        $dedicated += [double]$instance.DedicatedUsage
        $shared += [double]$instance.SharedUsage
    }
    [pscustomobject]@{ Dedicated = $dedicated; Shared = $shared }
}

function Start-Sample([Diagnostics.Process]$Process) {
    [pscustomobject]@{
        Process  = $Process
        Cpu      = $Process.TotalProcessorTime
        Switches = Get-ThreadSwitchCounts $Process.Id
    }
}

function Write-Sample([string]$Title, $Sample, [double]$ElapsedSeconds) {
    $process = $Sample.Process
    $process.Refresh()
    if ($process.HasExited) {
        Write-Output "$Title (PID $($process.Id)): exited during the measurement"
        return
    }
    $cpuSeconds = ($process.TotalProcessorTime - $Sample.Cpu).TotalSeconds
    $switches = Get-SwitchesSince $Sample.Switches (Get-ThreadSwitchCounts $process.Id)
    $gpu = Get-GpuMemory $process.Id

    Write-Output "$Title (PID $($process.Id))"
    Write-Row 'Private bytes' (Format-MiB $process.PrivateMemorySize64)
    Write-Row 'Working set' (Format-MiB $process.WorkingSet64)
    Write-Row 'Handles' (Format-Number $process.HandleCount 'N0')
    if ($null -eq $gpu) {
        Write-Row 'GPU memory' 'counters not available'
    } else {
        Write-Row 'GPU dedicated memory' (Format-MiB $gpu.Dedicated)
        Write-Row 'GPU shared memory' (Format-MiB $gpu.Shared)
    }
    Write-Row 'CPU, average' ((Format-Number (100.0 * $cpuSeconds / $ElapsedSeconds) 'N2') + ' % of one core')
    Write-Row 'Context switches/sec' ((Format-Number ($switches / $ElapsedSeconds) 'N1') + ' (all threads, average)')
}

function Find-CodexChild([int]$ParentId) {
    $child = Get-CimInstance -ClassName Win32_Process -Filter "ParentProcessId = $ParentId AND Name = '$CodexName'" |
        Select-Object -First 1
    if ($null -eq $child) { return $null }
    Get-Process -Id $child.ProcessId -ErrorAction SilentlyContinue
}

$appProcess = Get-CimInstance -ClassName Win32_Process -Filter "Name = '$AppName.exe'" |
    Where-Object { $_.CommandLine -notmatch '\sguard\s' } |
    Select-Object -First 1
$app = if ($appProcess) { Get-Process -Id $appProcess.ProcessId -ErrorAction SilentlyContinue }
if ($null -eq $app) {
    [Console]::Error.WriteLine("$AppName is not running. Start the app, then run this script again.")
    exit 1
}

$codex = Find-CodexChild $app.Id
$appSample = Start-Sample $app
$codexSample = $null
if ($null -ne $codex) { $codexSample = Start-Sample $codex }

Write-Output "Measuring $AppName (PID $($app.Id)) for $Seconds s..."
$clock = [Diagnostics.Stopwatch]::StartNew()
Start-Sleep -Seconds $Seconds
$elapsed = $clock.Elapsed.TotalSeconds
Write-Output ''

Write-Sample $AppName $appSample $elapsed
Write-Output ''
if ($null -eq $codexSample) {
    Write-Output 'Codex app-server: not running at the start of the measurement'
} else {
    Write-Sample 'Codex app-server' $codexSample $elapsed
}

Write-Output ''
if (Test-Path -LiteralPath $TimingsPath) {
    Write-Output 'Last 10 lines of timings.log'
    Get-Content -LiteralPath $TimingsPath -Tail 10 | ForEach-Object { Write-Output "  $_" }
} else {
    Write-Output 'timings.log: not found'
}

if ($app.HasExited) { exit 1 }
