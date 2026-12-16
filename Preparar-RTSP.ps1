# Componente de vídeo opcional para o perfil atual. Não altera o PATH.
param([string]$Pacote)
$ErrorActionPreference='Stop'
if (-not [Environment]::Is64BitOperatingSystem) { throw 'O componente RTSP requer Windows de 64 bits.' }
$source='https://files.pythonhosted.org/packages/d9/07/73b19acba7237928a8199c5526d9370b842bf51db457c4cbe835d7d2b9cd/imageio_ffmpeg-0.8.2-py3-none-win_amd64.whl'
$archiveHash='c5d528e1daa9c17c71d7a600c31e1a0983ca739a20dd014159b2b7431b0b1ea7'
$binaryHash='3256173F3F8BFFD7DF12227C68ADF68025EDB1832273A9530688A7BB1ED8EDEC'
$folder=Join-Path $env:LOCALAPPDATA 'DispositivosEthernet\video\9.0.2'
$target=Join-Path $folder 'ffmpeg.exe'
if(Test-Path -LiteralPath $target){
    if((Get-FileHash -LiteralPath $target).Hash -eq $binaryHash){Write-Output 'RTSP já preparado.';return}
    throw 'Já existe outro arquivo no destino. Confira a pasta de vídeo antes de preparar o componente.'
}
$download=$null
$stage=Join-Path $folder (([guid]::NewGuid()).ToString()+'.tmp')
try{
    if(!$Pacote){
        $download=Join-Path ([IO.Path]::GetTempPath()) (([guid]::NewGuid()).ToString()+'.whl')
        Invoke-WebRequest -Uri $source -OutFile $download -UseBasicParsing
        $Pacote=$download
    }
    $packagePath=(Resolve-Path -LiteralPath $Pacote).Path
    if((Get-FileHash -LiteralPath $packagePath).Hash -ne $archiveHash){throw 'Pacote de vídeo com SHA-256 inesperado.'}
    New-Item -Path $folder -ItemType Directory -Force | Out-Null
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $archive=[IO.Compression.ZipFile]::OpenRead($packagePath)
    try{
        $entry=$archive.GetEntry('imageio_ffmpeg/binaries/ffmpeg-win-x86_64-v9.0.2.exe')
        [IO.Compression.ZipFileExtensions]::ExtractToFile($entry,$stage)
    }finally{$archive.Dispose()}
    if((Get-FileHash -LiteralPath $stage).Hash -ne $binaryHash){throw 'Componente de vídeo com SHA-256 inesperado.'}
    [IO.File]::Move($stage,$target)
    Write-Output "FFmpeg 9.0.2 disponível em $target"
}finally{
    if($download -and (Test-Path -LiteralPath $download)){Remove-Item -LiteralPath $download}
    if(Test-Path -LiteralPath $stage){Remove-Item -LiteralPath $stage}
}
