$ErrorActionPreference='Stop'
Push-Location $PSScriptRoot
try{
foreach($arch in 'x64','x86'){
$exe=(Resolve-Path "../pacote/DispositivosEthernet-6.17.0-$arch.exe").Path
$links=('{"op":"links"}'| & $exe --rede|Out-String|ConvertFrom-Json).data
$l=$links|Where-Object {$_.up -and $_.ip}|Select-Object -First 1
if(!$l){throw "no adapter"}
$server=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Parse($l.ip),0)
$server.Start()
$p=[Diagnostics.Process]::new()
$p.StartInfo=[Diagnostics.ProcessStartInfo]::new($exe,'--rede')
$p.StartInfo.UseShellExecute=$false
$p.StartInfo.CreateNoWindow=$true
$p.StartInfo.RedirectStandardInput=$true
$p.StartInfo.RedirectStandardOutput=$true
$p.StartInfo.StandardOutputEncoding=[Text.Encoding]::UTF8
try{
 [void]$p.Start()
 foreach($scenario in 'review','success','sha256','sha512','wrongSerial','factoryRejected','badId','lostReply','loginDenied','cgi'){
 $op=if($scenario -eq 'review'){'maintenance_identity'}else{'reboot'}
 $calls=@()

 $q=@{op=$op;mode="web";previous=$l.ip;url="http://$($l.ip):$($server.LocalEndpoint.Port)";user="mock";password="dummy";rpcRestart=($scenario -ne "cgi");rebootReview=($op -eq "maintenance_identity");serial="MOCK";adapter=$l.id;local=$l.ip}
 $p.StandardInput.WriteLine(($q|ConvertTo-Json -Compress))
 $read=$p.StandardOutput.ReadLineAsync()
 $watch=[Diagnostics.Stopwatch]::StartNew()
 $count=0
 :serve while(!$read.IsCompleted -and $watch.Elapsed.TotalSeconds -lt 20){
 if(!$server.Pending()){Start-Sleep -Milliseconds 20;continue}
 $client=$server.AcceptTcpClient()
 try{
 if($client.Client.RemoteEndPoint.Address.ToString() -ne $l.ip){continue};$stream=$client.GetStream();$stream.ReadTimeout=3000
 $reader=[IO.StreamReader]::new($stream)
 $line=$reader.ReadLine()
 if($scenario -eq 'cgi'){
 if($line -notmatch 'action=get(SystemInfo|SoftwareVersion) '){throw 'Unexpected command sent to mock'}
 $info=$line.Contains("getSystemInfo")
 $auth=$false
 while($h=$reader.ReadLine()){if($h -match '^Authorization: Digest'){$auth=$true}}
 if(!$auth){$resp="HTTP/1.1 401 Unauthorized`r`nWWW-Authenticate: Digest realm=`"mock`", nonce=`"abcdef1234`", qop=`"auth`"`r`nContent-Length: 0`r`nConnection: close`r`n`r`n"}
 else{
 $count++
 $body=if($info){"deviceType=VIP-9440-D-ULTRA-IA-FT`r`nserialNumber=MOCK`r`n"}else{"version=3.146.00IB001.0.R,build:2025-04-09`r`n"}
 $resp="HTTP/1.1 200 OK`r`nContent-Length: $($body.Length)`r`nConnection: close`r`n`r`n$body"
 }

 }else{
 if($line -notmatch '^POST /RPC2(_Login)? HTTP/'){throw 'Unexpected transport'}
 $length=0
 while($h=$reader.ReadLine()){
 if($h -match '^Content-Length: (\d+)'){$length=[int]$Matches[1]}
 if($h -match '^Expect: 100-continue'){$stream.Write([Text.Encoding]::ASCII.GetBytes("HTTP/1.1 100 Continue`r`n`r`n"))}
 }
 if($length -le 0 -or $length -gt 4096){throw 'Length'}
 $chars=[char[]]::new($length)
 if($reader.ReadBlock($chars,0,$length) -ne $length){throw 'Incomplete request'}
 $v=(-join $chars)|ConvertFrom-Json
 $calls+=$v.method
 if($v.id -ne $calls.Count -or ($v.id -gt 1 -and $v.session -ne 'mock-session')){throw 'ID or session'}
 $reply=@{id=$v.id;session="mock-session";result=$true}
 switch($v.method){
 'global.login' {
 if($line -notmatch '/RPC2_Login ' -or $v.params.clientType -ne 'Web5.0'){throw 'Login path'}
 if($v.id -eq 1){
 if($v.params.password -ne ''){throw 'First login'}
 $reply.result=$false
 $reply.params=@{realm="test";random="123";encryption="Default"}
 if($scenario -like 'sha*'){$reply.params.authorityType=@("Digest-$scenario");$reply.params.qop=@("auth")}
 }else{
 if($v.id -ne 2){throw 'Repeated login'}
 if($scenario -like 'sha*'){
 $bits=$scenario.Substring(3)
 if($v.params.password.Length -ne ([int]$bits/4) -or $v.params.cnonce.Length -ne 32 -or $v.params.'request-uri' -ne '/'){throw 'SHA proof'}
 }else{
 function Get-TestDigest([string]$s){[Convert]::ToHexString([Security.Cryptography.MD5]::HashData([Text.Encoding]::UTF8.GetBytes($s)))}
 if($v.params.password -cne (Get-TestDigest ("mock:123:"+(Get-TestDigest "mock:test:dummy")))){throw 'Default proof'}
 }
 if($scenario -eq 'loginDenied'){$reply.result=$false}
 }
 }
 'magicBox.getSystemInfo' {$reply.params=@{deviceType="VIP-9440-D-ULTRA-IA-FT";serialNumber="MOCK"};if($scenario -eq 'wrongSerial'){$reply.params.serialNumber='OTHER'}}
 'magicBox.getSoftwareVersion' {$reply.params=@{version="3.146.00IB001.0.R"}}
 'magicBox.factory.instance' {$reply.result=77;if($scenario -eq 'factoryRejected'){$reply.result=$false};if($scenario -eq 'badId'){$reply.id=97}}
 'magicBox.reboot' {
 if($v.object -ne 77 -or $null -ne $v.params -or $v.id -ne 6){throw 'Invalid reboot'}
 if($scenario -eq 'lostReply'){continue serve}
 }
 'global.logout' {}
 default {throw 'Unexpected method'}
 }
 $body=$reply|ConvertTo-Json -Depth 6 -Compress
 $resp="HTTP/1.1 200 OK`r`nContent-Type: application/json`r`nContent-Length: $($body.Length)`r`nConnection: close`r`n`r`n$body"
 }
 $stream.Write([Text.Encoding]::ASCII.GetBytes($resp))
 }finally{$client.Dispose()}
 }
 if(!$read.IsCompleted){throw 'mock timeout'}
 $out=$read.Result|ConvertFrom-Json
 $sent=@($calls|Where-Object {$_ -eq "magicBox.reboot"}).Count
 $expected=$scenario -in 'success','sha256','sha512','review'
 if($out.ok -ne $expected -or $sent -ne [int]($scenario -in 'success','sha256','sha512','lostReply')){throw "$arch $scenario unexpected response $($out.error) $calls"}
 if(!$expected -and $scenario -ne 'lostReply' -and $out.phase -ne 'before_send'){throw 'Phase'}
 if($scenario -eq 'lostReply' -and $out.phase -ne 'sending'){throw 'Unconfirmed phase'}
 if($scenario -eq 'cgi' -and ($count -ne 1 -or $out.error -notmatch 'bloqueado')){throw 'CGI not blocked'}
 if($scenario -eq 'review' -and ($calls[-1] -ne 'global.logout' -or $out.data.serial -ne 'MOCK')){throw 'Review session'}
 "$arch $scenario OK"
 }
}finally{$server.Stop();$p.StandardInput.Close();[void]$p.WaitForExit(3000);$p.Dispose()}
}
}finally{Pop-Location}
