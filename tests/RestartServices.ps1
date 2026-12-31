$ErrorActionPreference='Stop'
Push-Location (Split-Path -Parent $PSScriptRoot)
try {
foreach($a in 'x64','x86'){
$exe=(Resolve-Path "./pacote/DispositivosEthernet-6.35.0-$a.exe").Path
$link=('{"op":"links"}' | & $exe --rede | Out-String | ConvertFrom-Json).data | Where-Object {$_.up -and $_.ip}| Select-Object -First 1
if(!$link){throw 'sem adaptador'}
$ip=$link.ip
$server=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Parse($ip),0)
$p=[Diagnostics.Process]::new()
$p.StartInfo=[Diagnostics.ProcessStartInfo]::new($exe,'--rede --sdk')
$p.StartInfo.UseShellExecute=$false
$p.StartInfo.CreateNoWindow=$true
$p.StartInfo.RedirectStandardInput=$true
$p.StartInfo.RedirectStandardOutput=$true
$p.StartInfo.StandardOutputEncoding=[Text.Encoding]::UTF8
try{
$server.Start();$port=$server.LocalEndpoint.Port
[void]$p.Start()
$q=@{op='return_status';mode='web';url="http://${ip}:$port/";previous=$ip;adapter=$link.id;local=$ip;restartPort=$port;rtspPort=$port;checkIdentity=$false}
$p.StandardInput.WriteLine(($q|ConvertTo-Json -Compress))
$read=$p.StandardOutput.ReadLineAsync()
foreach($type in 'HTTP','RTSP','TCP'){
$pending=$server.AcceptTcpClientAsync()
if(!$pending.Wait(12000)){throw "tempo $type $a"}
$c=$pending.Result
try{
if($type -eq 'TCP'){continue}
$s=$c.GetStream();$s.ReadTimeout=3000
$reader=[IO.StreamReader]::new($s)
$line=$reader.ReadLine()
if($line -notmatch '^(HEAD|OPTIONS) '){throw "consulta inesperada"}
while($reader.ReadLine()){}
$answer="$type/1.0 401 Unauthorized`r`nContent-Length: 0`r`nConnection: close`r`n`r`n"
$s.Write([Text.Encoding]::ASCII.GetBytes($answer))
}finally{$c.Dispose()}
}
if(!$read.Wait(8000)){throw 'sem retorno'}
$v=$read.Result|ConvertFrom-Json
if(!$v.ok -or !$v.data.online -or !$v.data.rtsp -or !$v.data.sdk -or $v.data.identity){throw $read.Result}
"$a HTTP/RTSP/TCP OK. Sem confirmação de identidade prematura."
}finally{$server.Stop();$p.StandardInput.Close();[void]$p.WaitForExit(4000);$p.Dispose()}
}
} finally {Pop-Location}
