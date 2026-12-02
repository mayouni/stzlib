# stzlib-logic R2 -- runs the measurement: for each program of data/PROGRAMS.txt, tier 1, SWI-Prolog, tier 1,
# SWI-Prolog -- alternated, so the drift of the machine falls on both arms -- each in its own process, one at a time.
#   powershell -NoProfile -ExecutionPolicy Bypass -File r2_run.ps1 -Engine <engine folder> [-Swipl <swipl.exe>] [-Only a,b]
# For each run it keeps out/<name>.<side>.<k>.log (the runner's RESULT line) and out/<name>.<side>.<k>.peak
# ("peak working set bytes|wall ms|done, limit or memory"), read from the process every 20 ms. A run past 900 s, or
# past 5 GB of working set, is stopped.
# The process driver is PowerShell because the peak working set is the operating system's to read; the runners are
# r2_tier1.haro and r2_swi.pl, and the table is written by r2_table.haro.
param(
    [string]$Engine = "D:\GitHub\_logic_engine",
    [string]$Haro = "D:\GitHub\haro\vm\zig-out\bin\haro.exe",
    [string]$Swipl = "D:\GitHub\_logic_tools\swipl-11.0.1-2\bin\swipl.exe",
    [string]$Only = "",
    [int]$LimitSeconds = 900,
    [long]$LimitBytes = 5GB
)
Set-Location $PSScriptRoot
[Environment]::CurrentDirectory = $PSScriptRoot
$env:STZ_ENGINE_DIR = $Engine
New-Item -ItemType Directory -Force out | Out-Null
$wanted = @()
if ($Only -ne "") { $wanted = $Only.Split(",") }

function Run-Once($exe, $argLine, $log, $peak) {
    $p = Start-Process -FilePath $exe -ArgumentList $argLine -WorkingDirectory $PSScriptRoot -RedirectStandardOutput $log -NoNewWindow -PassThru
    $max = 0
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $status = "done"
    while (-not $p.HasExited) {
        try { $p.Refresh(); if ($p.PeakWorkingSet64 -gt $max) { $max = $p.PeakWorkingSet64 } } catch {}
        if ($sw.Elapsed.TotalSeconds -gt $LimitSeconds) { try { $p.Kill() } catch {}; $status = "limit"; break }
        # this machine freezes under memory pressure rather than slowing down: a run past 5 GB is stopped
        if ($max -gt $LimitBytes) { try { $p.Kill() } catch {}; $status = "memory"; break }
        Start-Sleep -Milliseconds 20
    }
    $p.WaitForExit()
    $sw.Stop()
    "$max|$($sw.ElapsedMilliseconds)|$status" | Out-File -FilePath $peak -Encoding ascii
}

foreach ($line in Get-Content data\PROGRAMS.txt) {
    if ($line.StartsWith("#") -or $line.Trim() -eq "") { continue }
    $f = $line.Split("|") | ForEach-Object { $_.Trim() }
    $name = $f[0]; $preds = $f[3]
    if ($wanted.Count -gt 0 -and -not ($wanted -contains $name)) { continue }
    foreach ($k in 1, 2) {
        Run-Once $Haro "r2_tier1.haro $name out/$name.tier1.txt $preds" "out\$name.tier1.$k.log" "out\$name.tier1.$k.peak"
        Run-Once $Swipl "r2_swi.pl -- data/$name.pl out/$name.swi.txt $preds" "out\$name.swi.$k.log" "out\$name.swi.$k.peak"
    }
    Write-Output ("measured " + $name + "  " + (Get-Content "out\$name.tier1.1.peak") + "  " + (Get-Content "out\$name.swi.1.peak"))
}
