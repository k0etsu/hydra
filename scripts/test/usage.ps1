# CPU, memory and GPU use of a process and everything it started, averaged
# over a few seconds, as JSON.
param([int]$Id, [int]$Seconds = 6)
$all = Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId
$ErrorActionPreference = "Stop"
$ids = New-Object Collections.Generic.List[int]; $ids.Add($Id)
for ($i = 0; $i -lt $ids.Count; $i++) { $all | Where-Object { $_.ParentProcessId -eq $ids[$i] -and -not $ids.Contains([int]$_.ProcessId) } | ForEach-Object { $ids.Add([int]$_.ProcessId) } }
function CpuTimes { $t = @{}; Get-Process -Id $ids -ErrorAction SilentlyContinue | ForEach-Object { $t[$_.Id] = $_.TotalProcessorTime.TotalSeconds }; $t }
$a = CpuTimes; $clock = [Diagnostics.Stopwatch]::StartNew()
$engine = @(); $vram = @()
$samples = Get-Counter -Counter "\GPU Engine(*)\Utilization Percentage", "\GPU Process Memory(*)\Dedicated Usage" -SampleInterval 1 -MaxSamples $Seconds -ErrorAction SilentlyContinue
$b = CpuTimes; $elapsed = $clock.Elapsed.TotalSeconds
$cpu = 0.0; foreach ($k in $b.Keys) { if ($a.ContainsKey($k)) { $cpu += $b[$k] - $a[$k] } }
foreach ($s in $samples) {
  $mine = $s.CounterSamples | Where-Object { $_.InstanceName -match '^pid_(\d+)_' -and $ids.Contains([int]$Matches[1]) }
  $vram += ($mine | Where-Object Path -like "*dedicated usage" | Measure-Object CookedValue -Sum).Sum
  $engine += , @{ d3 = ($mine | Where-Object InstanceName -match "engtype_(3D|Graphics|Copy|Compute)" | Measure-Object CookedValue -Sum).Sum; dec = ($mine | Where-Object InstanceName -like "*engtype_videodecode*" | Measure-Object CookedValue -Sum).Sum }
}
$mem = @{}; Get-CimInstance Win32_PerfRawData_PerfProc_Process -Property IDProcess, WorkingSetPrivate | Where-Object { $ids.Contains([int]$_.IDProcess) } | ForEach-Object { $mem[[int]$_.IDProcess] = $_.WorkingSetPrivate }
@{
  cores = $cpu / $elapsed; cpuPercent = 100 * $cpu / $elapsed / [Environment]::ProcessorCount
  hydraMB = $mem[$Id] / 1MB; totalMB = ($mem.Values | Measure-Object -Sum).Sum / 1MB
  gpuPercent = ($engine | ForEach-Object { $_.d3 } | Measure-Object -Average).Average; decodePercent = ($engine | ForEach-Object { $_.dec } | Measure-Object -Average).Average
  vramMB = ($vram | Measure-Object -Average).Average / 1MB
} | ConvertTo-Json -Compress
