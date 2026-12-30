param([Parameter(Mandatory)][string]$Notas,[string]$Pasta=(Join-Path $PSScriptRoot 'pacote'))
$ErrorActionPreference='Stop'
$version=(Get-Content "$PSScriptRoot/Cargo.toml" | Select-String '^version = "(\d+\.\d+\.\d+)"$'| Select-Object -First 1).Matches[0].Groups[1].Value
if(!$version -or !$Notas.Trim() -or [Text.Encoding]::UTF8.GetByteCount($Notas) -gt 16000){throw 'Versão ou notas inválidas'}
$pub=[IO.File]::ReadAllText("$PSScriptRoot/src/update-key.hex").Trim().ToLowerInvariant()
$keyPath=Join-Path $env:LOCALAPPDATA 'DispositivosEthernet-Publicacao/ed25519-v1.dpapi'
$files=foreach($arch in 'x64','x86'){
    $file=Get-Item -LiteralPath (Join-Path $Pasta "DispositivosEthernet-$version-$arch.exe")
    if($file.VersionInfo.FileVersion -notin $version,"$version.0"){throw "Versão incorreta em $arch"}
    $reader=[IO.BinaryReader]::new($file.OpenRead())
    try{
        $reader.BaseStream.Position=60
        $reader.BaseStream.Position=$reader.ReadUInt32()
        $machine=if($arch -eq 'x64'){34404}else{332}
        if($reader.ReadUInt32() -ne 17744 -or $reader.ReadUInt16() -ne $machine){throw "Arquitetura incorreta em $arch"}
    }finally{$reader.Dispose()}
    [ordered]@{arch=$arch;size=$file.Length;sha256=(Get-FileHash $file.FullName).Hash.ToLowerInvariant()}
}
$signed=[ordered]@{schema='Flerno14/DispositivosEthernet/update/v1';version=$version;notes=$Notas;files=$files}|ConvertTo-Json -Compress -Depth 5
$js=@'
const crypto=require("node:crypto"), fs=require("node:fs")
const [key,msg,expected]=fs.readFileSync(0,"utf8").trim().split(" ")
const priv=crypto.createPrivateKey({key:Buffer.from(key,"base64"),type:"pkcs8",format:"der"})
const pub=crypto.createPublicKey(priv)
if(priv.asymmetricKeyType!=="ed25519"||Buffer.from(pub.export({format:"jwk"}).x,"base64url").toString("hex")!==expected)throw Error("Chave incorreta")
const data=Buffer.from(msg,"base64"),sig=crypto.sign(null,data,priv)
if(!crypto.verify(null,data,pub,sig))throw Error("Assinatura inválida")
console.log(sig.toString("hex"))
'@
$secret=[Security.Cryptography.ProtectedData]::Unprotect([IO.File]::ReadAllBytes($keyPath),$null,[Security.Cryptography.DataProtectionScope]::CurrentUser)
try{
    $signature=([Convert]::ToBase64String($secret)+' '+[Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($signed))+' '+$pub)| & node -e $js
    if($LASTEXITCODE -ne 0 -or $signature -cnotmatch '^[0-9a-f]{128}$'){throw 'Erro de assinatura'}
}finally{[Array]::Clear($secret,0,$secret.Length)}
$output=Join-Path $Pasta 'atualizacao.json'
$manifest=[ordered]@{signed=$signed;signature=$signature}|ConvertTo-Json -Compress
[IO.File]::WriteAllText($output,$manifest,[Text.UTF8Encoding]::new($false))
Get-FileHash $output
