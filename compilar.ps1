param([string]$Certificado)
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
Push-Location $PSScriptRoot
try {
    $metadata = cargo metadata --format-version 1 --no-deps --locked
    if ($LASTEXITCODE -ne 0) { throw 'Falha ao consultar a versão.' }
    $version = (($metadata | ConvertFrom-Json).packages | Where-Object name -eq 'ethernet').version
    if ($version -notmatch '^\d+\.\d+\.\d+$') { throw 'Versão inválida.' }
    $package = New-Item -ItemType Directory -Path pacote -Force
    $compiler = Join-Path $env:windir 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
    $sources = @('Engine.cs', 'CameraInit.cs', 'Network.cs', 'RangeDiscovery.cs', 'VendorDiscovery.cs', 'DeviceInterface.cs', 'WebCamera.cs', 'WebSystem.cs', 'Maintenance.cs', 'MacVerification.cs', 'Gateway.cs', 'CameraSystem.cs', 'Video.cs')
    $common = @('/nologo','/codepage:65001','/nowarn:0649','/r:System.Windows.Forms.dll','/r:System.Web.Extensions.dll')
    & $compiler @common /target:library /platform:anycpu /out:Rede.dll @sources
    if ($LASTEXITCODE -ne 0) { throw 'Falha ao compilar o componente de rede.' }
    $helper = "DispositivosEthernet-SDK32-$version.exe"
    $msvc = rustc -vV | Select-String 'host:.*-msvc'
    $sdkExe = "Sdk32.exe"
    & $compiler @common /target:exe /platform:x86 /define:SDK32 /main:Engine /out:Sdk32.exe @sources
    if ($LASTEXITCODE -ne 0) { throw 'Falha ao compilar o auxiliar SDK x86.' }
    # A assinatura altera os bytes. O executável principal verifica o hash final.
    Set-ReleaseSignature $sdkExe
    # Um arquivo recém-compilado pode estar ocupado durante a inspeção do Windows.
    $limit = (Get-Date).AddSeconds(240)
    while ($true) {
        try {
            $hash = (Get-FileHash -LiteralPath $sdkExe -ErrorAction Stop).Hash
            break
        } catch {
            if ((Get-Date) -ge $limit -or !(Test-Path -LiteralPath $sdkExe)) { throw }
            Start-Sleep -Seconds 2
        }
    }
    [IO.File]::WriteAllText("$PSScriptRoot\Sdk32.sha256",$hash)
    $target = if ($msvc) { 'x86_64-pc-windows-msvc' } else { 'x86_64-pc-windows-gnu' }
    cargo build --target $target --locked
    if ($LASTEXITCODE -ne 0) { throw 'Falha ao compilar a interface Rust.' }
    Copy-Item -LiteralPath "target\$target\debug\ethernet.exe" -Destination (Join-Path $package.FullName "DispositivosEthernet-$version.exe")
    Set-ReleaseSignature "pacote\DispositivosEthernet-$version.exe"
    Copy-Item -LiteralPath $sdkExe -Destination "target\$target\debug\$helper"
    Copy-Item -LiteralPath $sdkExe -Destination "pacote\$helper"
    Compress-Archive -LiteralPath "pacote\DispositivosEthernet-$version.exe","pacote\$helper",LEIA-ME.txt -DestinationPath "pacote\DispositivosEthernet-$version.zip" -Force
    Compress-Archive -Path src,tests,*.cs,Cargo.toml,Cargo.lock,compilar.ps1,versao.ps1,Preparar-RTSP.ps1,build.rs,LEIA-ME.txt -DestinationPath (Join-Path $package.FullName "Codigo-fonte-$version.zip") -Force
    Copy-Item -LiteralPath LEIA-ME.txt -Destination $package.FullName
} finally {
    Pop-Location
}






