# Testes sem credenciais reais, sem rede e sem chamar o SDK.
$ErrorActionPreference='Stop'
$asm=[Reflection.Assembly]::LoadFrom((Resolve-Path "$PSScriptRoot/../Rede.dll").Path)
$flags=[Reflection.BindingFlags]'Static,NonPublic'
$t=$asm.GetType("CameraInit")
$storage=$t.GetMethod("StorageStatus",$flags)
$clock=$asm.GetType('Request').GetMethod('ClockNotice',$flags)
$prepare=$t.GetMethod("PrepareChange",$flags)
$mask=$t.GetMethod('Mask',$flags)
function Assert-Result($expected,$actual){
 if($expected -ne $actual){throw "Esperado $expected, recebido $actual"}
}
Assert-Result '255.255.255.0' ($mask.Invoke($null,@(24)))
Assert-Result '255.255.252.0' ($mask.Invoke($null,@(22)))
Assert-Result '' ($clock.Invoke($null,@([double]59)))
Assert-Result $true ($clock.Invoke($null,@([double]39600)).Contains("11 h 0 min"))
Assert-Result $true ($clock.Invoke($null,@([double]-60)).Contains("atrasado"))
$b=[byte[]]::new(3076)
Assert-Result 'no_sd' ($storage.Invoke($null,@($b,3076,$true)))
Assert-Result 'no_disks' ($storage.Invoke($null,@($b,3076,$false)))
$b[0]=1
Assert-Result 'unsupported' ($storage.Invoke($null,@($b,4,$true)))
Assert-Result 'sd_unknown' ($storage.Invoke($null,@($b,3076,$true)))
$b[4]=200
Assert-Result 'sd_present' ($storage.Invoke($null,@($b,3076,$true)))
Assert-Result 'disks' ($storage.Invoke($null,@($b,3076,$false)))
$b[12]=2
Assert-Result 'error' ($storage.Invoke($null,@($b,3076,$true)))
$r=[Activator]::CreateInstance($asm.GetType('Request'))
$r.address='192.0.2.10';$r.previous='198.51.100.7';$r.gateway='192.0.2.1';$r.prefix=24
$r.user='test';$r.password='test'
foreach($size in 11764,19492){
 $data=[byte[]]::new($size)
 $data[278]=1;$data[204]=7
 $prepare.Invoke($null,@($data,$r))
 Assert-Result $size ([BitConverter]::ToInt32($data,0))
 Assert-Result 0 $data[278]
 Assert-Result 7 $data[204]
 Assert-Result $r.address ([Text.Encoding]::ASCII.GetString($data,8,64).TrimEnd([char]0))
 Assert-Result '255.255.255.0' ([Text.Encoding]::ASCII.GetString($data,76,64).TrimEnd([char]0))
 Assert-Result $r.gateway ([Text.Encoding]::ASCII.GetString($data,140,64).TrimEnd([char]0))
 foreach($case in @(@('gateway','198.51.100.1'),@('address',$r.previous),@('password','1234567890123456'),@('dhcp',$true))){
   $key=$case[0];$orig=$r.$key;$r.$key=$case[1];$blocked=$false
   try{$prepare.Invoke($null,@($data,$r))}catch{$blocked=$true}
   Assert-Result $true $blocked
   $r.$key=$orig
 }
}
$reader=$asm.GetType('CameraBackup').GetMethod('ReadBinary',$flags)
foreach($case in @(@('application/binarytet-stream;charset=utf-8',$true,$true),@('application/binarytet-stream',$false,$false),@('text/html',$true,$false))){
 $stream=[IO.MemoryStream]::new([byte[]]::new(1024))
 $ok=$false
 try{$ok=$reader.Invoke($null,@($stream,$stream.Length,$case[0],$case[1])).Length -eq 1024}catch{}finally{$stream.Dispose()}
 Assert-Result $case[2] $ok
}
'OK - relógio, armazenamento, configuração de rede e backup CGI'

