param([Parameter(Mandatory=$true)][string]$Version, [switch]$RequireSdk)
$ErrorActionPreference = 'Stop'
if ($Version -notmatch '^\d+\.\d+\.\d+$') { throw 'Versão inválida.' }
$bundle = Join-Path $PSScriptRoot "../pacote/DispositivosEthernet-$Version.zip"
$dir = Join-Path ([IO.Path]::GetTempPath()) ("Ethernet-" + [guid]::NewGuid())
function Read-MachineCode($path) {
    $file = [IO.BinaryReader]::new([IO.File]::OpenRead($path))
    try {
        $file.BaseStream.Position = 60
        $file.BaseStream.Position = $file.ReadInt32()
        if ($file.ReadUInt32() -ne 0x4550) {throw 'PE inválido.'}
        $file.ReadUInt16()
    } finally { $file.Dispose() }
}
function Read-Diagnostics($path) {
    $data = (& $path --diagnostico | Out-String) | ConvertFrom-Json
    if ($LASTEXITCODE -ne 0 -or $data.uiBits -ne 64 -or $data.bits -ne 64) { throw 'Falha no motor x64.' }
    return $data
}
try {
    Expand-Archive -LiteralPath $bundle -DestinationPath $dir
    $main = Join-Path $dir "DispositivosEthernet-$Version.exe"
    $helper = Join-Path $dir "DispositivosEthernet-SDK32-$Version.exe"
    if ((Read-MachineCode $main) -ne 0x8664 -or (Read-MachineCode $helper) -ne 0x14c) { throw 'Arquitetura incorreta.' }
    $info = Read-Diagnostics $main
    $info | ConvertTo-Json -Compress
    if ($info.sdkHost.state -notlike '32 bits*' -or ($RequireSdk -and !$info.sdkHost.ok)) { throw 'Falha no auxiliar.' }
    $blocked = ('{"op":"links"}' | & $helper --sdk32 | Out-String) | ConvertFrom-Json
    if ($blocked.ok -ne $false -or $blocked.phase -ne 'before_send') { throw 'Auxiliar aceitou operação geral.' }
    foreach ($request in @('{"op":"initialize"}','{"op":"scan","range":"invalid"}')) {
        $blocked = ($request | & $main --rede | Out-String) | ConvertFrom-Json
        if ($blocked.ok -ne $false -or $blocked.error -notlike '*auxiliar SDK*') { throw 'Motor aceitou operação x86.' }
    }
    Remove-Item -LiteralPath $helper
    if ((Read-Diagnostics $main).sdkHost.state -notlike '*mesma pasta*') { throw 'Ausência não detectada.' }
    [IO.File]::WriteAllText($helper,'invalid')
    if ((Read-Diagnostics $main).sdkHost.state -notlike '*incompat*') { throw 'Divergência não detectada.' }
    'OK - x64, x86, isolamento, ausência e integridade.'
} finally {
    foreach ($name in @("DispositivosEthernet-$Version.exe","DispositivosEthernet-SDK32-$Version.exe",'LEIA-ME.txt')) {
        $path = Join-Path $dir $name
        if (Test-Path -LiteralPath $path) { Remove-Item -LiteralPath $path }
    }
    if (Test-Path -LiteralPath $dir) { [IO.Directory]::Delete($dir) }
}
