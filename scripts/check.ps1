#requires -Version 5.1

$ErrorActionPreference = 'Stop'
$workspace = Split-Path -Parent $PSScriptRoot
$cargo = (Get-Command cargo -CommandType Application).Source
$runName = '{0:yyyyMMdd-HHmmssfff}-{1}' -f (Get-Date), $PID
$logDirectory = Join-Path (Join-Path $workspace 'logs') $runName
$null = New-Item -ItemType Directory -Path $logDirectory -Force

$checks = [ordered]@{
    fmt    = 'fmt --all --check'
    clippy = 'clippy --locked --workspace --all-targets -- -D warnings'
    test   = 'test --locked --workspace'
}

Write-Host "Logs at $logDirectory"
$exitCode = 0
foreach ($check in $checks.GetEnumerator()) {
    Write-Host "Running cargo $($check.Value)"
    $process = Start-Process -FilePath $cargo -ArgumentList $check.Value `
        -WorkingDirectory $workspace -NoNewWindow -PassThru -Wait `
        -RedirectStandardOutput (Join-Path $logDirectory "$($check.Key).stdout.log") `
        -RedirectStandardError (Join-Path $logDirectory "$($check.Key).stderr.log")
    Write-Host "$($check.Key) exited with code $($process.ExitCode)"
    if ($process.ExitCode -ne 0) {
        $exitCode = $process.ExitCode
    }
}
exit $exitCode
