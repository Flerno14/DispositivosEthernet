$ErrorActionPreference='Stop'
Push-Location (Split-Path -Parent $PSScriptRoot)
try {
$asm=[Reflection.Assembly]::LoadFrom((Resolve-Path Rede.dll).Path)
$flags=[Reflection.BindingFlags]'NonPublic,Static,Public'
$cl=$asm.GetType("CameraInit")
$send=$cl.GetMethod("SendRestart",$flags)
$match=$cl.GetMethod("SameCamera",$flags)
$req=[Activator]::CreateInstance($asm.GetType("Request"))
$req.op='reboot';$req.serial='MOCK';$req.mac='02-00-00-00-00-01';$req.previous='192.0.2.14'
$dev=[Activator]::CreateInstance($asm.GetType("Device"));$dev.IP=$req.previous;$dev.Info['serial']='MOCK';$dev.MAC=$req.mac
if(!$match.Invoke($null,@($dev,$req))){throw 'identity'}
$dev.MAC='02-00-00-00-00-03';if($match.Invoke($null,@($dev,$req))){throw 'wrong MAC'}
$dev.MAC=$req.mac;$dev.Info['serial']='OTHER';if($match.Invoke($null,@($dev,$req))){throw 'wrong SN'}
$script:calls=0
$ok=[Func[bool]]{$script:calls++;return $true}
$err=[Func[uint32]]{return [uint32]1}
$fail=[Func[bool]]{$script:calls++;return $false}
try{$send.Invoke($null,@($req,'OTHER',$ok,$err))}catch{if($_.Exception.ToString() -notmatch 'divergente'){throw}}
if($script:calls -ne 0){throw 'mismatch'}
$null=$send.Invoke($null,@($req,'MOCK',$ok,$err))
try{$send.Invoke($null,@($req,'MOCK',$ok,$err))}catch{if($_.Exception.ToString() -notmatch 'divergente'){throw}}
if($script:calls -ne 1){throw 'replay'}
$req=[Activator]::CreateInstance($asm.GetType("Request"))
$req.op='reboot';$req.serial='MOCK'
try{$send.Invoke($null,@($req,'MOCK',$fail,$err))}catch{if($_.Exception.ToString() -notmatch '00000001'){throw}}
try{$send.Invoke($null,@($req,'MOCK',$ok,$err))}catch{if($_.Exception.ToString() -notmatch 'divergente'){throw}}
if($script:calls -ne 2){throw 'retry'}
"Identidade, divergências, bloqueio de reenvio em sucesso e falha OK"
} finally {Pop-Location}
