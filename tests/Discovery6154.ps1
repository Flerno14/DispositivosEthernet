$ErrorActionPreference='Stop'
$asm=[Reflection.Assembly]::LoadFrom((Resolve-Path "$PSScriptRoot/../Rede.dll").Path)
$finish=$asm.GetType("Net").GetMethod('FinishDiscovery',[Reflection.BindingFlags]'Static,NonPublic')
$mac='02-00-00-00-00-01'
function New-TestObservation($ip,$source){
 $d=[Device]::new()
 $d.IP=$ip
 $d.Source=$source
 $d.MAC=$mac
 return $d
}
foreach($case in 'cache','confirmed','live','conflict','range'){
 $a=New-TestObservation '192.168.1.108' 'Cache ARP'
 $b=New-TestObservation '192.168.243.108' 'Cache ARP'
 $read=[Func[Collections.Generic.IEnumerable[Device]]]{return ,([Device[]]@($a,$b))}
 $initial=[DiscoveryResult]::new()
 $second=[DiscoveryResult]::new()
 $active=New-TestObservation $a.IP 'SDK Intelbras/Dahua'
 $active.Info['serial']='TEST1'
 $active.Info['initialization']='new'
 if($case -eq 'confirmed'){$second.Devices.Add($active)}
 if($case -eq 'live'){
    $initial.Devices.Add($active)
    $initial.Devices.Add((New-TestObservation $b.IP 'DHDiscover'))
 }
 if($case -eq 'conflict'){
    $other=New-TestObservation $a.IP 'DHDiscover'
    $other.MAC='02-00-00-00-00-02'
    $initial.Devices.Add($other)
 }
 $calls=[Collections.Generic.List[int]]::new()
 $retry=[Func[DiscoveryResult]]{$calls.Add(1);return $second}
 if($case -eq 'range'){$retry=$null}
 $result=$finish.Invoke($null,@([DiscoveryResult]::new(),[Device[]]@(),$initial,$read,$retry))
 $dev=$result.Devices
 if($case -in 'cache','confirmed' -and $calls.Count -ne 1){throw 'retry'}
 if($case -in 'cache','range' -and ($dev.Count -ne 2 -or $dev[0].Info['arp_candidates'] -ne '192.168.1.108, 192.168.243.108' -or $dev[0].Info['arp_candidates'] -ne $dev[1].Info['arp_candidates'])){throw 'group'}
 if($case -eq 'confirmed' -and ($dev.Count -ne 1 -or $dev[0].IP -ne $a.IP -or $dev[0].Info['initialization'] -ne 'new')){throw 'identity'}
 if($case -eq 'live' -and ($calls.Count -or $dev.Count -ne 2 -or $dev[0].Info.ContainsKey('arp_candidates'))){throw 'live'}
 if($case -eq 'conflict' -and ($dev.Count -ne 3 -or $dev[0].Info['conflict'] -ne 'true')){throw 'conflict'}
 "OK $case"
}
