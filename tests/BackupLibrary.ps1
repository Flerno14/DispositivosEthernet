$ErrorActionPreference='Stop'
$asm=[Reflection.Assembly]::LoadFrom((Resolve-Path "$PSScriptRoot/../Rede.dll").Path)
$type=$asm.GetType("CameraBackup")
$save=$type.GetMethod('Save',[Reflection.BindingFlags]'Static,NonPublic')
$list=$type.GetMethod('ListCopies',[Reflection.BindingFlags]'Static,NonPublic')
$root=Join-Path ([IO.Path]::GetTempPath()) ("DE-Library-"+[guid]::NewGuid().ToString("N"))
$files=@()
try {
    if($list.Invoke($null,@($root.PSObject.BaseObject,$null)).rows.Count){throw "Empty library"}
    $rejected=$false
    try{$null=$list.Invoke($null,@($root.PSObject.BaseObject,"gone.debackup"))}catch{$rejected=$true}
    if(!$rejected){throw "Missing folder during paging"}
    $rejected=$false
    try{$null=$list.Invoke($null,@($PSCommandPath.PSObject.BaseObject,$null))}catch{$rejected=$true}
    if(!$rejected){throw "File in place of a directory"}
    $data=[Text.Encoding]::UTF8.GetBytes('sample-content')
    foreach($i in 1..26){
        $method=@('SDK','ONVIF','CGI')[$i%3]
        $result=$save.Invoke($null,@($root.PSObject.BaseObject,'TEST','SN1','A','V1',$data.PSObject.BaseObject,$method.PSObject.BaseObject))
        $files+=$result.file
    }
    $bad=$files[-1]
    $blob=[IO.File]::ReadAllBytes($bad)
    $blob[-1]=$blob[-1] -bxor 1
    [IO.File]::WriteAllBytes($bad,$blob)
    $page=$list.Invoke($null,@($root.PSObject.BaseObject,$null))
    if($page.total -ne 26 -or $page.rows.Count -ne 24 -or !$page.next){throw 'Page 1'}
    $last=$list.Invoke($null,@($root.PSObject.BaseObject,$page.next.PSObject.BaseObject))
    if($last.rows.Count -ne 2 -or $last.next){throw 'Page 2'}
    $rows=@($page.rows)+@($last.rows)
    if(@($rows|Where-Object {!$_.receipt}).Count -ne 1){throw 'Corruption'}
    if(@($rows.name | Sort-Object -Unique).Count -ne 26){throw 'Duplicates'}
    if(@($rows|Where-Object {$_.receipt.serial -eq 'SN1'}).Count -ne 25){throw 'Identity'}
    $utc=[DateTimeOffset]::UtcNow.ToUnixTimeSeconds()
    foreach($row in $rows){if($row.receipt -and (!$row.receipt.createdUnix -or [Math]::Abs($utc-$row.receipt.createdUnix) -gt 300)){throw "UTC timestamp"}}
    if(($rows|ConvertTo-Json -Depth 6) -match 'sample-content'){throw 'Content'}
    $rejected=$false
    try{$null=$list.Invoke($null,@($root.PSObject.BaseObject,'../outside.debackup'))}catch{$rejected=$true}
    if(!$rejected){throw 'Cursor'}
    "OK $([IntPtr]::Size*8) bits - 25 verified, 1 damaged, 2 pages, invalid cursor rejected"
}finally{
    foreach($file in $files){if([IO.Path]::GetDirectoryName($file) -eq $root){[IO.File]::Delete($file)}}
    if([IO.Directory]::Exists($root)){[IO.Directory]::Delete($root)}
}
