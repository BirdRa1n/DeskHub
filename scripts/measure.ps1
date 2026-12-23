# Measures private memory and CPU of the release build. Takes about one minute.
# Starts its own agent and window, and stops only those.
param([int]$Seconds = 15)
$ErrorActionPreference = 'Stop'
# Keeps the user's history out of the test.
if (-not $env:HUB_DATA_DIR) { $env:HUB_DATA_DIR = Join-Path ([IO.Path]::GetTempPath()) 'hub-measure' }
$bin = Join-Path $PSScriptRoot '..\target\release'

function Measure-Process($Process, $Label) {
    $Process.Refresh()
    $cpu = $Process.TotalProcessorTime.TotalMilliseconds
    $clock = [Diagnostics.Stopwatch]::StartNew()
    Start-Sleep -Seconds $Seconds
    $Process.Refresh()
    if ($Process.HasExited) { throw "$Label exited during the measurement" }
    $used = $Process.TotalProcessorTime.TotalMilliseconds - $cpu
    # Same counter as Task Manager's "Memory" column.
    $counter = Get-CimInstance Win32_PerfFormattedData_PerfProc_Process -Filter "IDProcess=$($Process.Id)"
    [pscustomobject]@{
        Scenario            = $Label
        PrivateWorkingSetMB = [math]::Round($counter.WorkingSetPrivate / 1MB, 1)
        PrivateCommitMB     = [math]::Round($Process.PrivateMemorySize64 / 1MB, 1)
        CpuPercentOfOneCore = [math]::Round(100 * $used / $clock.Elapsed.TotalMilliseconds, 3)
    }
}

$agent = Start-Process "$bin\hub-agent.exe" -ArgumentList '--background' -PassThru
$ui = $null
try {
    Start-Sleep -Seconds 3
    if ($agent.HasExited) { throw 'the agent exited; is another one already running?' }
    Measure-Process $agent 'agent idle'
    $ui = Start-Process "$bin\hub-ui.exe" -PassThru
    Start-Sleep -Seconds 5
    Measure-Process $ui 'window open, idle'
    Measure-Process $agent 'agent after serving the window'
}
finally {
    foreach ($p in @($ui, $agent)) { if ($p -and -not $p.HasExited) { Stop-Process -Id $p.Id } }
}
