param([Parameter(Mandatory=$true)][string]$Version, [switch]$RequireSdk)
$ErrorActionPreference = 'Stop'
if ($Version -notmatch '^\d+\.\d+\.\d+-rc\.\d+$') { throw 'Versão inválida.' }
function Read-MachineCode($path) {
    $file = [IO.BinaryReader]::new([IO.File]::OpenRead($path))
    try {
        $file.BaseStream.Position = 60
        $file.BaseStream.Position = $file.ReadInt32()
        if ($file.ReadUInt32() -ne 0x4550) {throw 'PE inválido.'}
        $file.ReadUInt16()
    } finally { $file.Dispose() }
}
foreach ($arch in 'x64','x86') {
    $dir = Join-Path ([IO.Path]::GetTempPath()) ("Ethernet-" + [guid]::NewGuid())
    $name="DispositivosEthernet-$Version-$arch.exe"
    $exe=Join-Path $dir $name
    $bits=if($arch -eq 'x64'){64}else{32}
    $code=if($bits -eq 64){0x8664}else{0x14c}
    try {
        [void][IO.Directory]::CreateDirectory($dir)
        Copy-Item -LiteralPath (Join-Path $PSScriptRoot "../pacote/$name") -Destination $exe
        if((Read-MachineCode $exe) -ne $code){throw "PE incorreto em $arch"}
        $result=(& $exe --diagnostico | Out-String) | ConvertFrom-Json
        if($LASTEXITCODE -or $result.uiBits -ne $bits -or $result.bits -ne $bits){throw "Motor incompatível em $arch"}
        if ($RequireSdk -and !($result.sdkLoaded -and $result.sdk.ok -and $result.sdkHost.ok)){throw "SDK ausente em $arch"}
        $links = ('{"op":"links"}' | & $exe --rede | Out-String) | ConvertFrom-Json
        if($LASTEXITCODE -or !$links.ok){throw "Consulta local falhou em $arch"}
        if(@(Get-ChildItem -LiteralPath $dir -Force).Count -ne 1){throw "Arquivos inesperados em $arch"}
        "$arch OK - interface $($result.uiBits), motor $($result.bits), SDK $($result.sdk.version), carregado $($result.sdkLoaded)"
    } finally {
        if(Test-Path -LiteralPath $exe){Remove-Item -LiteralPath $exe}
        if(Test-Path -LiteralPath $dir){[IO.Directory]::Delete($dir)}
    }
}