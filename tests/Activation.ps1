# Offline. Exercises discovery evidence only, without loading NetSDK or sending credentials.
$ErrorActionPreference='Stop'
$asm=[Reflection.Assembly]::LoadFrom((Resolve-Path "$PSScriptRoot/../Rede.dll").Path)
$t=$asm.GetType('CameraInit')
$flags=[Reflection.BindingFlags]'Static,NonPublic'
$device=$t.GetNestedType("Evidence",[Reflection.BindingFlags]'NonPublic')
$resolve=$t.GetMethod("Resolve",$flags)
$valid=$t.GetMethod("ValidAddress",$flags)
$inputDevice=[Activator]::CreateInstance($t.GetNestedType("Input"))
$inputDevice.mac='02-00-00-00-00-01'
$inputDevice.serial='CAM1'
$inputDevice.ip='192.0.2.8'
if(!$valid.Invoke($null,@($inputDevice.ip))){throw 'IPv4'}
foreach($bad in '/0','::1','0.0.0.0','127.0.0.1','239.1.2.3','192.0.2.999'){
 if($valid.Invoke($null,@($bad))){throw "Invalid IPv4 accepted"}
}
function New-Observation {
 $item=[Activator]::CreateInstance($device)
 $item.mac='02:00:00:00:00:01'
 $item.ip=$inputDevice.ip
 $item.serial=$inputDevice.serial
 $item.state=1
 $item.reset=6
 return $item
}
foreach($field in 'duplicate','missing','mac','serial','ip','state','reset'){
 $items=[Activator]::CreateInstance($resolve.GetParameters()[0].ParameterType)
 if($field -ne 'missing'){
   $items.Add((New-Observation))
   $second=New-Observation
   switch($field){
    mac {$second.mac='02:00:00:00:00:02'}
    serial {$second.serial='CAM2'}
    ip {$second.ip='192.0.2.9'}
    state {$second.state=2}
    reset {$second.reset=0}
   }
   $items.Add($second)
 }
 $arguments=[object[]]::new(2)
 $arguments[0]=$items
 $arguments[1]=$inputDevice
 $accepted=$false
 try{$e=$resolve.Invoke($null,$arguments);$accepted=($e.state -eq 1 -and $e.reset -eq 6)}
 catch{if($_.Exception.GetBaseException().GetType() -ne [Exception]){throw}}
 if($accepted -ne ($field -eq 'duplicate')){throw "Invalid decision: $field"}
}
"OK - activation identity and IPv4 validation"
