$ErrorActionPreference='Stop'
$assembly=[Reflection.Assembly]::LoadFrom((Resolve-Path "$PSScriptRoot/../Rede.dll").Path)
$plan=$assembly.GetType("RangeDiscovery").GetMethod("Plan",[Reflection.BindingFlags]'Static,NonPublic')
function Get-ValidatedPlan([string[]]$intervals){
    $argsPlan=[object[]]::new(1)
    $argsPlan[0]=$intervals
    $plan.Invoke($null,$argsPlan)
}
$valid=@('192.0.2.1-192.0.2.2','198.51.100.1-198.51.100.3')
if(@(Get-ValidatedPlan $valid).Count -ne 5){throw 'Intervalos separados'}
if(@(Get-ValidatedPlan @('10.1.0.0-10.1.1.255','10.2.0.0-10.2.1.255')).Count -ne 1024){throw 'Limite'}
foreach($bad in @('192.0.2.2-192.0.2.12','192.0.2.99-192.0.2.90','10.1.0.0-10.1.3.255')){
    $refused=$false
    try{Get-ValidatedPlan @($valid[0],$bad)|Out-Null}catch{$refused=$true}
    if(!$refused){throw "Aceitou $bad"}
}
$device=$assembly.GetType('Device')
$resultType=$assembly.GetType('DiscoveryResult')
$merge=$resultType.GetMethod('Consolidate',[Reflection.BindingFlags]'Instance,NonPublic')
foreach($conflict in @($false,$true)){
    $result=[Activator]::CreateInstance($resultType)
    $list=[Array]::CreateInstance($device,2)
    for($i=0;$i -lt 2;$i++){
        $d=[Activator]::CreateInstance($device)
        $d.IP='192.0.2.1'
        $d.MAC=if($conflict -and $i){'02-00-00-00-00-02'}else{'02-00-00-00-00-01'}
        $d.Source=if($i){'DHDiscover'}else{'SDK'}
        $list[$i]=$d
    }
    $arg=[object[]]::new(1)
    $arg[0]=$list
    $merge.Invoke($result,$arg)
    if($conflict){
        if($result.Devices.Count -ne 2 -or $result.Devices[1].Info['conflict'] -ne 'true'){throw 'Conflito'}
    }elseif($result.Devices.Count -ne 1 -or $result.Devices[0].Info['origins'] -notmatch 'DHDiscover'){throw 'Fusão'}
}
'Faixas, limite, sobreposição, duplicatas e conflito OK'
foreach($stale in @($true,$false)){
 $result=[Activator]::CreateInstance($resultType)
 $list=[Array]::CreateInstance($device,2)
 for($i=0;$i -lt 2;$i++){
    $d=[Activator]::CreateInstance($device)
    $d.IP="192.0.2.$($i+1)"
    $d.MAC="02-00-00-00-00-01"
    $d.Source=if(!$i){"SDK Intelbras/Dahua"}elseif($stale){"Cache ARP"}else{"DHDiscover"}
    if(!$i){$d.Info["serial"]="SIM01"}
    $list[$i]=$d
 }
 $arg=[object[]]::new(1)
 $arg[0]=$list
 $merge.Invoke($result,$arg)
 if($result.Devices.Count -ne (2-[int]$stale)){throw "Tratamento de cache indevido"}
}
'OK - cache sem resposta e MAC duplicado ativo'
