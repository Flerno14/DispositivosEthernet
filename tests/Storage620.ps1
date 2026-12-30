# Offline fixtures. No login, SDK call or network access.
$ErrorActionPreference='Stop'
Add-Type -AssemblyName System.Web.Extensions
$asm=[Reflection.Assembly]::LoadFrom((Resolve-Path "$PSScriptRoot/../Rede.dll").Path)
$flags=[Reflection.BindingFlags]'Static,NonPublic'
$decode=$asm.GetType('CameraInit').GetMethod('DecodeVolumes',$flags)
$web=$asm.GetType('RpcRestart').GetMethod('DiskSnapshot',$flags)
$json=New-Object System.Web.Script.Serialization.JavaScriptSerializer
function Assert-Field($expected,$actual){if($expected -ne $actual){throw "Expected $expected, received $actual"}}
$b=[byte[]]::new(28)
$b[0]=2
$b[4]=100
$b[8]=30
$b[12]=1
$b[13]=1
$b[16]=200
$b[20]=20
$b[24]=18
$b[25]=2
$b[27]=1
$units=$decode.Invoke($null,@($b,28,$false))
Assert-Field 2 $units.Length
Assert-Field 'active' $units[0].state
Assert-Field 'rw' $units[0].access
Assert-Field 30 $units[0].free
Assert-Field 'fault' $units[1].state
Assert-Field 'ro' $units[1].access
Assert-Field 'remote' $units[1].scope
$b[12]=0
$sd=$decode.Invoke($null,@($b,28,$true))
Assert-Field 'sleep' $sd[0].state
Assert-Field $true $sd[0].label.StartsWith('SD')
foreach($len in 0,4,27,29){
 $blocked=$false
 try{$null=$decode.Invoke($null,@($b,$len,$true))}catch{$blocked=$true}
 Assert-Field $true $blocked
}
$records=$json.DeserializeObject('[{"Name":"/dev/mmc0","State":"Success","Detail":[{"Type":"ReadWrite","TotalBytes":8589934592,"UsedBytes":2147483648,"IsError":false},{"Type":"ReadOnly","IsFsChecking":true}]},{"Name":"device","State":"Error"},{"Name":"other","State":"Unknown"}]')
$r=$web.Invoke($null,@('192.0.2.1',$records))
Assert-Field 4 $r.units.Count
Assert-Field 'active' $r.units[0].state
Assert-Field 6442450944 $r.units[0].free
Assert-Field 'checking' $r.units[1].state
Assert-Field 'fault' $r.units[2].state
Assert-Field 'unknown' $r.units[3].state
Assert-Field $null $r.units[3].total
$bad=$json.DeserializeObject('[{"State":"Success","Detail":[{"Type":"ReadWrite","TotalBytes":100,"UsedBytes":20,"FreeBytes":99,"IsError":false}]}]')
$r=$web.Invoke($null,@('192.0.2.1',$bad))
Assert-Field $true $r.partial
Assert-Field $null $r.units[0].free
'OK - SDK and web volume fixtures'
