$ErrorActionPreference='Stop'
Push-Location (Split-Path -Parent $PSScriptRoot)
try{
$asm=[Reflection.Assembly]::LoadFrom((Resolve-Path Rede.dll).Path)
$cl=$asm.GetType('RpcRestart')
$flags=[Reflection.BindingFlags]'NonPublic,Static'
$latest=$cl.GetMethod('Latest',$flags)
$advance=$cl.GetMethod('Advanced',$flags)
$first=[DateTime]::ParseExact('2026-12-22 13:30:00','yyyy-MM-dd HH:mm:ss',[Globalization.CultureInfo]::InvariantCulture)
function Read-TestSegment([int]$start,[int]$end,[int]$bytes,[string]$path='/mnt/dvr/mmc1p2_0/day/test.dav'){
    $f=[Collections.Generic.Dictionary[string,object]]::new()
    $f['FilePath']=$path
    $f['Channel']=0
    $f['VideoStream']='Main'
    $f['StartTime']=$first.AddSeconds($start).ToString('yyyy-MM-dd HH:mm:ss')
    $f['EndTime']=$first.AddSeconds($end).ToString('yyyy-MM-dd HH:mm:ss')
    $f['Length']=$bytes
    $argsForQuery=[object[]]::new(3)
    $argsForQuery[0]=[object[]]@($f)
    $argsForQuery[1]='mmc1'
    $argsForQuery[2]=$first.AddSeconds(28)
    return $latest.Invoke($null,$argsForQuery)
}
if($null -ne (Read-TestSegment -300 -290 500)){throw 'accepted stale file'}
if($null -ne (Read-TestSegment -300 20 500 '/mnt/dvr/sda/other.dav')){throw 'accepted another disk'}
$a=Read-TestSegment -50 -3 100
if(!$a){throw 'no sample'}
foreach($test in @(@(-50,20,100,$false),@(-50,-3,200,$false),@(-50,20,210,$true),@(2,23,10,$true),@(-70,24,310,$false))){
    $b=Read-TestSegment $test[0] $test[1] $test[2]
    if($advance.Invoke($null,@($a,$b,$first)) -ne $test[3]){throw "Unexpected growth result $test"}
}
'OK - recent MMC, age, wrong disk, unchanged size, unchanged time, growth, rollover, older segment'
}finally{Pop-Location}
