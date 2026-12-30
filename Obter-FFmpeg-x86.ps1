# Somente para recompilação do projeto.
param([string]$Pacote)
$ErrorActionPreference='Stop'
$url='https://github.com/defisym/FFmpeg-Builds-Win32/releases/download/autobuild-2026-12-16-05-51/ffmpeg-n8.1.4-41-gffe6cbcbb3-win32-gpl-8.1.zip'
$hash='349eb647d30ea77f08c5aa60747cc6b22603d1b4ada4fac7898b3617dc3f6e88'
$exeHash='44F186A9BA8D2A36179FF45D7A56591F9DDBCA3729C6E551C3A4964ACCB6D864'
$dest=Join-Path $PSScriptRoot 'ffmpeg-8.1.4-win32.exe'
$temp=Join-Path $PSScriptRoot ([guid]::NewGuid().ToString('N')+'.tmp')
$download=$null
try {
    if(!$Pacote){
        $download=[IO.Path]::GetTempFileName()
        Invoke-WebRequest -Uri $url -OutFile $download -UseBasicParsing -TimeoutSec 240
        $Pacote=$download
    }
    if((Get-FileHash -LiteralPath $Pacote).Hash -ne $hash){throw 'Pacote Win32 divergente.'}
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $zip=[IO.Compression.ZipFile]::OpenRead((Resolve-Path -LiteralPath $Pacote).Path)
    try {
        $item=$zip.GetEntry('ffmpeg-n8.1.4-41-gffe6cbcbb3-win32-gpl-8.1/bin/ffmpeg.exe')
        [IO.Compression.ZipFileExtensions]::ExtractToFile($item,$temp)
    } finally { $zip.Dispose() }
    if((Get-FileHash -LiteralPath $temp).Hash -ne $exeHash){throw 'FFmpeg Win32 divergente.'}
    if(Test-Path -LiteralPath $dest){
        if((Get-FileHash -LiteralPath $dest).Hash -ne $exeHash){throw 'O arquivo de destino é diferente.'}
    } else { [IO.File]::Move($temp,$dest) }
} finally {
    if(Test-Path -LiteralPath $temp){Remove-Item -LiteralPath $temp}
    if($download -and (Test-Path -LiteralPath $download)){Remove-Item -LiteralPath $download}
}
