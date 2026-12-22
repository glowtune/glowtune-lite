#requires -Version 5.1
# Samples one process the same way every time, so builds can be compared.
# Memory: private working set (Task Manager's "Memory"), in MiB.
# Use the same warm-up for every build. For playback, start it when the song starts.
# CPU: processor time used, as a share of all logical cores (as Task Manager shows it).
param(
    [Parameter(Mandatory)][int]$Id,
    [int]$WarmupSeconds = 120,
    [int]$Seconds = 60,
    [int]$Every = 5
)
$ErrorActionPreference = 'Stop'
$cores = [Environment]::ProcessorCount

Start-Sleep -Seconds $WarmupSeconds
$process = Get-Process -Id $Id
$cpuStart = $process.TotalProcessorTime.TotalSeconds
$clock = [Diagnostics.Stopwatch]::StartNew()
$memory = @()
$committed = @()
while ($clock.Elapsed.TotalSeconds -lt $Seconds) {
    Start-Sleep -Seconds $Every
    $row = Get-CimInstance Win32_PerfRawData_PerfProc_Process -Filter "IDProcess=$Id"
    $memory += $row.WorkingSetPrivate / 1MB
    # Recorded as well: the working set can drop while a process is quiet.
    $committed += $row.PrivateBytes / 1MB
}
$process.Refresh()
$cpu = 100 * ($process.TotalProcessorTime.TotalSeconds - $cpuStart) / $clock.Elapsed.TotalSeconds / $cores
$stats = $memory | Measure-Object -Minimum -Maximum -Average
$private = ($committed | Measure-Object -Average).Average
# Child processes (Settings and its web view) would make the numbers unfair.
$children = @(Get-CimInstance Win32_Process -Filter "ParentProcessId=$Id").Count
'memory MiB avg {0:N1} (min {1:N1}, max {2:N1}) | private bytes {8:N1} | CPU {3:N3}% of {4} cores | {5} samples over {6:N0} s | child processes {7}' -f `
    $stats.Average, $stats.Minimum, $stats.Maximum, $cpu, $cores, $stats.Count, $clock.Elapsed.TotalSeconds, $children, $private
