param([string]$Certificado,[ValidateSet("x64","x86","ambas")][string]$Arquitetura="ambas")
$ErrorActionPreference = 'Stop'
function Set-ReleaseSignature([string]$Path) {
    if (!$Certificado) { return }
    $result = Set-AuthenticodeSignature -LiteralPath $Path -Certificate $signer -HashAlgorithm SHA256
    if ($result.Status -ne 'Valid' -or (Get-AuthenticodeSignature -LiteralPath $Path).Status -ne 'Valid') {
        throw "Assinatura inválida em $Path."
    }
}
if ($Certificado) {
    if ($Certificado -notmatch '^[a-fA-F0-9]{40}$') { throw 'Identificador de certificado inválido.' }
    $signer = Get-ChildItem Cert:\CurrentUser\My,Cert:\LocalMachine\My -CodeSigningCert |
        Where-Object { $_.Thumbprint -eq $Certificado -and $_.HasPrivateKey -and $_.NotBefore -le (Get-Date) -and $_.NotAfter -gt (Get-Date) } |
        Select-Object -First 1
    if (!$signer) { throw 'Certificado de assinatura de código indisponível.' }
}
$savedPath=$env:PATH
Push-Location $PSScriptRoot
try {
    $metadata = cargo metadata --format-version 1 --no-deps --locked
    if ($LASTEXITCODE -ne 0) { throw 'Falha ao consultar a versão.' }
    $version = (($metadata | ConvertFrom-Json).packages | Where-Object name -eq 'ethernet').version
    if ($version -notmatch '^\d+\.\d+\.\d+$') { throw 'Versão inválida.' }
    $package = New-Item -ItemType Directory -Path pacote -Force
    $compiler = Join-Path $env:windir 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
    $sources = @('StorageHealth.cs', 'Encoder.cs', 'Engine.cs', 'RpcRestart.cs', 'CameraInit.cs', 'CameraSdk.cs', 'Network.cs', 'RangeDiscovery.cs', 'VendorDiscovery.cs', 'DeviceInterface.cs', 'WebCamera.cs', 'WebSystem.cs', 'Maintenance.cs', 'CameraBackup.cs', 'MacVerification.cs', 'Gateway.cs', 'CameraSystem.cs', 'Video.cs')
    $common = @('/nologo','/codepage:65001','/nowarn:0649','/r:System.Security.dll','/r:System.Windows.Forms.dll','/r:System.Web.Extensions.dll')
    & $compiler @common /target:library /optimize+ /platform:anycpu /out:Rede.dll @sources
    if ($LASTEXITCODE -ne 0) { throw 'Falha ao compilar o componente de rede.' }
    function Compress-Decoder([string]$arch) {
    if ($arch -eq 'x86') {
        $ff = Join-Path $PSScriptRoot 'ffmpeg-8.1.4-win32.exe'
        if (!(Test-Path -LiteralPath $ff)) { & "$PSScriptRoot\Obter-FFmpeg-x86.ps1" }
        if ((Get-FileHash -LiteralPath $ff).Hash -ne '44F186A9BA8D2A36179FF45D7A56591F9DDBCA3729C6E551C3A4964ACCB6D864') {throw 'FFmpeg Win32 de origem inválido.'}
    } else {
    $ff = Join-Path $env:LOCALAPPDATA 'DispositivosEthernet\video\9.0.2\ffmpeg.exe'
    if (!(Test-Path -LiteralPath $ff)) { & "$PSScriptRoot\Preparar-RTSP.ps1" }
    if ((Get-FileHash -LiteralPath $ff).Hash -ne '3256173F3F8BFFD7DF12227C68ADF68025EDB1832273A9530688A7BB1ED8EDEC') {throw 'FFmpeg de origem inválido.'}
    }
    $inFile=[IO.File]::OpenRead($ff)
    try {
        $outFile=[IO.File]::Create("$PSScriptRoot\ffmpeg-$arch.gz")
        try {
            $gz=[IO.Compression.GZipStream]::new($outFile,[IO.Compression.CompressionLevel]::Optimal)
            try { $inFile.CopyTo($gz) } finally { $gz.Dispose() }
        } finally { $outFile.Dispose() }
    } finally { $inFile.Dispose() }
    }
    $abi = if ((rustc -vV | Select-String 'host:.*-msvc')) { 'msvc' } else { 'gnu' }
    foreach ($arch in @('x64','x86')) {
        if ($Arquitetura -ne 'ambas' -and $Arquitetura -ne $arch) {continue}
        $env:PATH=$savedPath
        $mingw=Join-Path $PSScriptRoot '../rustbuild/build-i686/mingw32/bin'
        if($arch -eq 'x86' -and $abi -eq 'gnu' -and (Test-Path "$mingw/i686-w64-mingw32-gcc.exe")){$env:PATH="$mingw;$savedPath"}
        Compress-Decoder $arch
        $cpu = if ($arch -eq 'x64') {'x86_64'} else {'i686'}
        $target = "$cpu-pc-windows-$abi"
        $exe = "pacote\DispositivosEthernet-$version-$arch.exe"
        $env:NETSDK_FILE=if($arch -eq 'x64') {Join-Path $env:LOCALAPPDATA 'DispositivosEthernet\NetSDK\Win64-92777\dhnetsdk.dll'} else {Join-Path ${env:ProgramFiles(x86)} 'IP Utility\dhnetsdk.dll'}
        $expected=if($arch -eq 'x64'){'E5463ED074E8094C2E6A5F2D048E005CE3FF505B3432A746EE645FE556DD3A6E'}else{'5875E81E9ED250AE50E31DF06B50855607C6BBDF99F51E8C343C53B90677AB80'}
        if($arch -eq 'x86' -and !(Test-Path -LiteralPath $env:NETSDK_FILE)){
            $cacheRoot=Join-Path $env:LOCALAPPDATA 'DispositivosEthernet'
            $cached=Get-ChildItem -Path "$cacheRoot/*/dhnetsdk.dll" -File -ErrorAction SilentlyContinue |
                Where-Object {(Get-FileHash -LiteralPath $_.FullName).Hash -eq $expected} |
                Select-Object -First 1
            if(!$cached){throw "SDK x86 ausente. Confira a instalação do IP Utility ou a cópia local do SDK validado."}
            $env:NETSDK_FILE=$cached.FullName
        }
        if((Get-FileHash -LiteralPath $env:NETSDK_FILE).Hash -ne $expected){throw "SDK de origem inválido para $arch"}
        cargo build --release --target $target --locked
        if ($LASTEXITCODE -ne 0) { throw "Falha ao compilar $arch." }
        $destRoot=if($env:CARGO_TARGET_DIR){$env:CARGO_TARGET_DIR}else{'target'}
        Copy-Item -LiteralPath "$destRoot\$target\release\ethernet.exe" -Destination $exe
        Set-ReleaseSignature $exe
    }
    if ($Arquitetura -eq 'ambas') {
        $diagnostic = Get-Content -LiteralPath tests/Graficos.ps1 -Raw
        foreach ($arch in 'x64','x86') {
            $hash = (Get-FileHash "pacote/DispositivosEthernet-$version-$arch.exe").Hash
            $diagnostic = $diagnostic.Replace("HASH"+$arch.Substring(1), $hash)
        }
        $diagnostic | Set-Content "pacote/Diagnostico-Servidor-$version.ps1" -Encoding utf8
    }
    Compress-Archive -Path src,tests,Assinar-Atualizacao.ps1,*.cs,Cargo.toml,Cargo.lock,compilar.ps1,versao.ps1,Preparar-RTSP.ps1,Obter-FFmpeg-x86.ps1,Preparar-NetSDK64.ps1,FFmpeg-x86-LICENSE.txt,build.rs,LEIA-ME.txt -DestinationPath (Join-Path $package.FullName "Codigo-fonte-$version.zip") -Force
    Copy-Item -LiteralPath LEIA-ME.txt -Destination $package.FullName
} finally {
    $env:PATH=$savedPath
    Pop-Location
}






