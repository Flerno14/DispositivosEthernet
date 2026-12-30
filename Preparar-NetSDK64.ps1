param([string]$Arquivo = "$HOME\Downloads\General_NetSDK_Eng_Win64_IS_V3.061.0000002.0.R.261113.7z")
$ErrorActionPreference='Stop'
$archiveHash='CBAD8560FC574A7B106E7A73B8F9CB6D65DFBE2A62D1F0CF1A838C70B4A62E4E'
$dllHash='E5463ED074E8094C2E6A5F2D048E005CE3FF505B3432A746EE645FE556DD3A6E'
$dir=Join-Path $env:LOCALAPPDATA 'DispositivosEthernet\NetSDK\Win64-92777'
$dest=Join-Path $dir 'dhnetsdk.dll'
if(Test-Path -LiteralPath $dest){
    if ((Get-FileHash -LiteralPath $dest).Hash -eq $dllHash){Write-Output 'NetSDK Win64 já verificado.'; return}
    throw 'Já existe uma DLL diferente no destino. Verifique sua origem antes de continuar.'
}
if((Get-FileHash -LiteralPath $Arquivo).Hash -ne $archiveHash){throw 'Pacote diferente da versão validada.'}
$seven=Join-Path $env:ProgramFiles '7-Zip\7z.exe'
if(!(Test-Path -LiteralPath $seven)){throw 'É necessário o 7-Zip para ler o pacote oficial.'}
$stage=Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid().ToString())
$file=Join-Path $stage 'dhnetsdk.dll'
try {
    & $seven e $Arquivo "-o$stage" 'Bin\dhnetsdk.dll' -y | Out-Null
    if($LASTEXITCODE -ne 0 -or (Get-FileHash -LiteralPath $file).Hash -ne $dllHash){throw 'Falha na verificação do NetSDK.'}
    [void][IO.Directory]::CreateDirectory($dir)
    [IO.File]::Copy($file,$dest,$false)
    if((Get-FileHash -LiteralPath $dest).Hash -ne $dllHash){throw 'Falha ao validar a cópia local.'}
    Write-Output 'NetSDK Win64 preparado para este usuário.'
} finally {
    if(Test-Path -LiteralPath $file){Remove-Item -LiteralPath $file}
    if(Test-Path -LiteralPath $stage){[IO.Directory]::Delete($stage)}
}
