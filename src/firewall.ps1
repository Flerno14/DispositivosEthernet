$ErrorActionPreference='Stop'
$ProgressPreference='SilentlyContinue'
[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false)
$exe=$env:DE_FW_EXE
$local=$env:DE_FW_LOCAL
$remote=$env:DE_FW_REMOTE
$mode=$env:DE_FW_MODE
$tag='Dispositivos Ethernet - UDP v1'
$prefix='DE-Discovery-'
function Test-HostIp([string]$text){
    $ip=[Net.IPAddress]::None
    if(![Net.IPAddress]::TryParse($text,[ref]$ip) -or $ip.AddressFamily -ne 'InterNetwork' -or $ip.ToString() -ne $text){return $false}
    $first=$ip.GetAddressBytes()[0]
    return ($first -gt 0 -and $first -lt 224 -and $first -ne 127)
}
function Read-Owned($rule){
    if($rule.Name -cnotmatch '^DE-Discovery-[a-f0-9]{32}$' -or $rule.Group -cne $tag -or $rule.Direction -ne 'Inbound' -or $rule.Action -ne 'Allow'){return}
    $port=$rule|Get-NetFirewallPortFilter
    $addr=$rule|Get-NetFirewallAddressFilter
    $prog=($rule|Get-NetFirewallApplicationFilter).Program
    $lip=$addr.LocalAddress -join ','
    $rip=$addr.RemoteAddress -join ','
    if($port.Protocol -notin 'UDP','17' -or ($port.LocalPort -join ',') -ne 'Any' -or (($port.RemotePort|Sort-Object) -join ',') -ne '37810,5050' -or !$prog -or $prog -eq 'Any' -or !(Test-HostIp $lip) -or !(Test-HostIp $rip)){return}
    $p=[string]$rule.Profile
    if($p -notin 'Public','Private','Domain'){return}
    [pscustomobject]@{id=$rule.Name;program=$prog;local=$lip;remote=$rip;profile=$p;current=($prog -eq $exe);active=($active.ContainsKey($rule.Name) -and $rule.Enabled -eq 'True')}
}
try {
    if($mode -notin 'read','add','remove' -or !(Test-HostIp $local) -or !$exe){exit 21}
    $active=@{}
    $effective=@(Get-NetFirewallRule -PolicyStore ActiveStore -Direction Inbound)
    foreach($r in $effective){
        if($r.Name -like 'DE-Discovery-*' -and $r.Enabled -eq 'True' -and $r.Action -eq 'Allow' -and $r.PolicyStoreSourceType -eq 'Local'){$active[$r.Name]=$true}
    }
    $owned=@(Get-NetFirewallRule -PolicyStore PersistentStore -Direction Inbound | Where-Object {$_.Name -like 'DE-Discovery-*'} | ForEach-Object {Read-Owned $_})
    if($mode -eq 'remove'){
        $match=@($owned|Where-Object {$_.id -ceq $env:DE_FW_ID -and $_.local -eq $local -and $_.remote -eq $remote -and $_.profile -ceq $env:DE_FW_PROFILE})
        if($match.Count -ne 1){exit 22}
        Remove-NetFirewallRule -Name $match[0].id -PolicyStore PersistentStore
        exit 0
    }
    $nic=@(Get-NetIPAddress -AddressFamily IPv4 -IPAddress $local)
    if($nic.Count -ne 1){exit 23}
    $category=@(Get-NetConnectionProfile -InterfaceIndex $nic[0].InterfaceIndex)
    if($category.Count -ne 1){exit 23}
    $profile=([string]$category[0].NetworkCategory).Replace('DomainAuthenticated','Domain')
    if($profile -notin 'Public','Private','Domain'){exit 23}
    $policy=Get-NetFirewallProfile -Name $profile -PolicyStore ActiveStore
    $enabled=$policy.Enabled -eq 'True'
    $allowed=$policy.AllowLocalFirewallRules -ne 'False' -and $policy.AllowInboundRules -ne 'False'
    $block=$false
    foreach($rule in $effective){
        if($rule.Action -ne 'Block' -or $rule.Enabled -ne 'True' -or ([string]$rule.Profile -notmatch "Any|$profile")){continue}
        if(($rule|Get-NetFirewallApplicationFilter).Program -eq $exe -and ($rule|Get-NetFirewallPortFilter).Protocol -in 'UDP','17','Any'){$block=$true;break}
    }
    if($mode -eq 'read'){
        [pscustomobject]@{enabled=$enabled;allowed=$allowed;blocked=$block;profile=$profile;rules=$owned}|ConvertTo-Json -Depth 4 -Compress
        exit 0
    }
    if($profile -cne $env:DE_FW_PROFILE -or !(Test-HostIp $remote) -or $local -eq $remote){exit 23}
    if(!$enabled -or !$allowed -or $block){exit 24}
    if(@($owned|Where-Object {$_.current -and $_.profile -eq $profile -and $_.local -eq $local -and $_.remote -eq $remote}).Count){exit 25}
    $name=$prefix+[guid]::NewGuid().ToString('N')
    $newRule=@{Name=$name;DisplayName="Dispositivos Ethernet - $remote para $local ($profile)";Group=$tag;PolicyStore='PersistentStore';Profile=$profile;Direction='Inbound';Action='Allow';Protocol='UDP';RemotePort=@('37810','5050');RemoteAddress=$remote;LocalAddress=$local;Program=$exe;Enabled='True'}
    New-NetFirewallRule @newRule | Out-Null
    try{
        $check=Get-NetFirewallRule -PolicyStore ActiveStore -Name $name
        $item=Read-Owned $check
        if(!$item.current -or $item.local -ne $local -or $item.remote -ne $remote -or $item.profile -ne $profile -or $check.Enabled -ne 'True' -or $check.PolicyStoreSourceType -ne 'Local'){throw 'inactive'}
    }catch{
        try{Remove-NetFirewallRule -Name $name -PolicyStore PersistentStore}catch{exit 27}
        exit 26
    }
    exit 0
}catch{
    if($_.Exception -is [UnauthorizedAccessException] -or $_.CategoryInfo.Category -eq 'PermissionDenied'){exit 28}
    exit 29
}