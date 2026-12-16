$ErrorActionPreference = 'Stop'
Push-Location $PSScriptRoot
try {
    $metadata = cargo metadata --format-version 1 --no-deps --locked
    if ($LASTEXITCODE -ne 0) { throw 'Falha ao consultar a versão.' }
    $version = (($metadata | ConvertFrom-Json).packages | Where-Object name -eq 'ethernet').version
    if ($version -notmatch '^\d+\.\d+\.\d+$') { throw 'Versão inválida.' }
    $package = New-Item -ItemType Directory -Path pacote -Force
    $compiler = Join-Path $env:windir 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
    & $compiler /nologo /codepage:65001 /nowarn:0649 /r:System.Windows.Forms.dll /target:library /out:Rede.dll /r:System.Web.Extensions.dll Engine.cs CameraInit.cs Network.cs RangeDiscovery.cs VendorDiscovery.cs DeviceInterface.cs WebCamera.cs WebSystem.cs Maintenance.cs MacVerification.cs Gateway.cs CameraSystem.cs Video.cs
    if ($LASTEXITCODE -ne 0) { throw 'Falha ao compilar o componente de rede.' }
    $target = if ((rustc -vV | Select-String 'host:.*-msvc')) { 'i686-pc-windows-msvc' } else { 'i686-pc-windows-gnu' }
    cargo build --target $target --locked
    if ($LASTEXITCODE -ne 0) { throw 'Falha ao compilar a interface Rust.' }
    Copy-Item -LiteralPath "target\$target\debug\ethernet.exe" -Destination (Join-Path $package.FullName "DispositivosEthernet-$version.exe")
    Compress-Archive -Path src,tests,*.cs,Cargo.toml,Cargo.lock,compilar.ps1,versao.ps1,Preparar-RTSP.ps1,build.rs,LEIA-ME.txt -DestinationPath (Join-Path $package.FullName "Codigo-fonte-$version.zip") -Force
    Copy-Item -LiteralPath LEIA-ME.txt -Destination $package.FullName
} finally {
    Pop-Location
}






