# Offline tests. Replace every system cmdlet with a fixture before invoking the policy.
$ErrorActionPreference='Stop'
$code=Get-Content "$PSScriptRoot/../src/firewall.ps1" -Raw
$code=$code.Replace('Get-NetFirewall','Read-Fake').Replace('New-NetFirewallRule','New-FakeRule').Replace('Remove-NetFirewallRule','Remove-FakeRule').Replace('Get-NetIPAddress','Read-FakeIp').Replace('Get-NetConnectionProfile','Read-FakeProfileType')
if($code -match '(?i)\w+-Net(Firewall|IP|Connection)'){throw 'Unmocked command'}
$code=$code -replace 'exit (\d+)','return $1'
$run=[scriptblock]::Create($code)
function Read-FakeIp { @{InterfaceIndex=14} }
function Read-FakeProfileType { @{NetworkCategory='Public'} }
function Read-FakeProfile { @{Enabled='True';AllowLocalFirewallRules=$script:policy;AllowInboundRules='True'} }
function Read-FakeRule {param($Name)
 if($Name -and $script:inactive){throw 'not active'}
 if($script:row){$script:row}
}
function Read-FakeApplicationFilter {process{ @{Program=$_.Program} }}
function Read-FakePortFilter {process{ @{LocalPort='Any';RemotePort=$_.RemotePort;Protocol=$_.Protocol} }}
function Read-FakeAddressFilter {process{ @{LocalAddress=$_.LocalAddress;RemoteAddress=$_.RemoteAddress} }}
function New-FakeRule {
 param($Name,$Group,$PolicyStore,$Profile,$Direction,$Action,$Protocol,$Program,$Enabled,$RemotePort,$LocalAddress,$RemoteAddress,$DisplayName)
 if($PolicyStore -ne 'PersistentStore' -or $Profile -ne 'Public' -or $Direction -ne 'Inbound' -or $Action -ne 'Allow' -or $Protocol -ne 'UDP' -or $Program -ne 'C:\test.exe' -or $RemoteAddress -ne '192.168.1.108' -or $LocalAddress -ne '10.100.20.11' -or ($RemotePort -join ',') -ne '37810,5050'){throw 'wrong scope'}
 $script:row=[pscustomobject]@{Name=$Name;Group=$Group;Program=$Program;Enabled=$Enabled;Direction=$Direction;Action=$Action;Profile=$Profile;Protocol=$Protocol;RemotePort=$RemotePort;LocalAddress=$LocalAddress;RemoteAddress=$RemoteAddress;PolicyStoreSourceType='Local'}
}
function Remove-FakeRule {param($Name,$PolicyStore)
 if($script:row.Name -ne $Name -or $PolicyStore -ne 'PersistentStore'){throw 'unowned'}
 $script:row=$null
}
function Assert-Exit($mode,$expected){
 $env:DE_FW_MODE=$mode
 $result=& $run
 if("$result" -ne "$expected"){throw "$mode expected $expected got $result"}
 "OK $mode $expected"
}
$env:DE_FW_EXE='C:\test.exe'
$env:DE_FW_LOCAL='10.100.20.11'
$env:DE_FW_REMOTE='192.168.1.108'
$env:DE_FW_PROFILE='Public'
$script:row=$null
$script:policy='False'
Assert-Exit add 24
$script:policy='True'
$script:inactive=$true
Assert-Exit add 26
if($script:row){throw 'rollback failed'}
$script:inactive=$false
Assert-Exit add 0
Assert-Exit add 25
$env:DE_FW_MODE='read'
$report=((& $run)[0]|ConvertFrom-Json)
if(!$report.rules[0].current -or !$report.rules[0].active){throw 'inactive'}
$env:DE_FW_ID=$script:row.Name
$env:DE_FW_EXE='C:\updated.exe'
$report=((& $run)[0]|ConvertFrom-Json)
if($report.rules[0].current){throw 'stale'}
$script:row.Group='foreign'
Assert-Exit remove 22
$script:row.Group='Dispositivos Ethernet - UDP v1'
$env:DE_FW_PROFILE='Domain'
Assert-Exit remove 22
Assert-Exit add 23
$env:DE_FW_PROFILE='Public'
Assert-Exit remove 0
if($script:row){throw 'not removed'}
Assert-Exit remove 22
