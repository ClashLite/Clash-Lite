param([int[]]$Roots,[string]$OutputFile,[int]$Samples=12)
$ErrorActionPreference='Stop'
$last=@{}
$timer=[Diagnostics.Stopwatch]::StartNew()
$rows=for($i=0;$i -lt $Samples;$i++){
    Start-Sleep -Milliseconds ([Math]::Max(0,[int]($i*1000-$timer.ElapsedMilliseconds)))
    $all=Get-CimInstance Win32_PerfRawData_PerfProc_Process
    $ids=@($Roots)
    do {
        $children=@($all | Where-Object {$_.CreatingProcessID -in $ids -and $_.IDProcess -notin $ids})
        $ids+=@($children | ForEach-Object IDProcess)
    } while ($children.Count)
    $tree=@($all | Where-Object IDProcess -in $ids)
    foreach($id in $Roots){if($id -notin $tree.IDProcess){throw "Missing $id"}}
    foreach($p in $tree){
        $prev=$last[$p.IDProcess]
        $cpu=if($prev){
            100.0*($p.PercentProcessorTime-$prev.PercentProcessorTime)/($p.Timestamp_Sys100NS-$prev.Timestamp_Sys100NS)/[Environment]::ProcessorCount
        }
        $last[$p.IDProcess]=$p
        [pscustomobject]@{sample=$i;process=$p.Name -replace '#\d+$','';privateWS=$p.WorkingSetPrivate;commit=$p.PrivateBytes;cpu=$cpu;threads=$p.ThreadCount;handles=$p.HandleCount}
    }
}
$rows|Export-Csv -NoTypeInformation -Encoding utf8 -Path $OutputFile
$rows|Group-Object process|ForEach-Object { "$($_.Name) $([math]::Round(($_.Group|Measure-Object privateWS -Sum).Sum/1MB/$Samples,2)) MiB" }
