# Read-only snapshot, restricted to the selected ClashLite process tree.
param([int]$ClientId)
$ErrorActionPreference = 'Stop'
if (!$ClientId) {
    $allClients = @(Get-CimInstance Win32_Process -Filter "Name='clashlite.exe'" -Property ProcessId,ParentProcessId)
    $clients = @($allClients | Where-Object { $_.ParentProcessId -notin $allClients.ProcessId })
    if ($clients.Count -ne 1) { throw 'Specify -ClientId for exactly one ClashLite instance.' }
    $ClientId = $clients[0].ProcessId
}
if ((Get-Process -Id $ClientId).ProcessName -ne 'clashlite') { throw 'Expected clashlite.exe.' }

$processes = Get-CimInstance Win32_Process -Property Name,ProcessId,ParentProcessId
$tree = @($ClientId)
for ($i = 0; $i -lt $tree.Count; $i++) {
    $tree += @($processes | Where-Object { $_.ParentProcessId -eq $tree[$i] -and $_.ProcessId -notin $tree } |
        Select-Object -ExpandProperty ProcessId)
}
$memory = Get-CimInstance Win32_PerfRawData_PerfProc_Process -Property IDProcess,WorkingSetPrivate
$rows = foreach ($process in $processes) {
    if ($process.ProcessId -notin $tree) { continue }
    $counter = $memory | Where-Object IDProcess -eq $process.ProcessId
    if (!$counter) { throw 'Process tree changed during sampling. Retry once stable.' }
    $group = if ($process.ProcessId -eq $ClientId) { 'ClashLite' }
        elseif ($process.Name -eq 'clashlite.exe') { 'GPUI' }
        elseif ($process.ParentProcessId -eq $ClientId) { 'Core' }
        else { 'Other' }
    [pscustomobject]@{ Group = $group; Bytes = $counter.WorkingSetPrivate }
}
foreach ($group in 'ClashLite','GPUI','Core','Other') {
    $members = @($rows | Where-Object Group -eq $group)
    $bytes = [long](($members | Measure-Object Bytes -Sum).Sum)
    [pscustomobject]@{ Group = $group; Count = $members.Count; Bytes = $bytes; MiB = [math]::Round($bytes / 1MB, 2) }
}
