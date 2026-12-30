param([string]$Version='6.2.0-rc.3',[ValidateSet('x64','x86')][string[]]$Arch=@('x64','x86'))
$ErrorActionPreference='Stop'
if ($Version -notmatch '^\d+\.\d+\.\d+-rc\.\d+$') {throw 'Versão inválida.'}
$old=$env:LOCALAPPDATA
try {
    foreach($a in $Arch){
        $test=Join-Path ([IO.Path]::GetTempPath()) ('TesteVideo-'+[guid]::NewGuid().ToString('N'))
        [void][IO.Directory]::CreateDirectory($test)
        $env:LOCALAPPDATA=Join-Path $test 'perfil'
        $name="DispositivosEthernet-$Version-$a.exe"
        $exe=Join-Path $test $name
        Copy-Item -LiteralPath (Join-Path $PSScriptRoot "../pacote/$name") -Destination $exe
        $sub=if($a -eq 'x86'){'DispositivosEthernet\video\8.1.4-41-ffe6cbcbb3-x86\ffmpeg.exe'}else{'DispositivosEthernet\video\9.0.2\ffmpeg.exe'}
        $ff=Join-Path $env:LOCALAPPDATA $sub
        $bits=if($a -eq 'x86'){32}else{64}
        $d=(& $exe --diagnostico | Out-String) | ConvertFrom-Json
        if(!$d.sdkLoaded -or $d.bits -ne $bits -or $d.ffmpeg -notlike '*SHA-256 validado*'){throw "Diagnóstico $a - $($d.ffmpeg) $($d.error)"}
        $hash=(Get-FileHash -LiteralPath $ff).Hash
        $machine=if($a -eq 'x86'){332}else{34404}
        foreach($path in @($exe,$ff,(Get-ChildItem -Path $env:LOCALAPPDATA -Recurse -File -Filter dhnetsdk.dll).FullName)){
            $reader=[IO.BinaryReader]::new([IO.File]::OpenRead($path))
            try {
                $reader.BaseStream.Position=60
                $reader.BaseStream.Position=$reader.ReadInt32()+4
                if($reader.ReadUInt16() -ne $machine){throw "Arquitetura divergente em $path"}
            } finally {$reader.Dispose()}
        }
        $expected=if($a -eq 'x86'){'44F186A9BA8D2A36179FF45D7A56591F9DDBCA3729C6E551C3A4964ACCB6D864'}else{'3256173F3F8BFFD7DF12227C68ADF68025EDB1832273A9530688A7BB1ED8EDEC'}
        if($hash -ne $expected){throw 'Hash inválido'}
        $stamp=(Get-Item -LiteralPath $ff).LastWriteTimeUtc
        $d=(& $exe --diagnostico | Out-String) | ConvertFrom-Json
        if($d.ffmpeg -notlike '*SHA-256 validado*' -or (Get-Item -LiteralPath $ff).LastWriteTimeUtc -ne $stamp){throw 'Falha na reutilização'}
        $env:LOCALAPPDATA=Join-Path $test 'integridade'
        $fake=Join-Path $env:LOCALAPPDATA $sub
        [void][IO.Directory]::CreateDirectory((Split-Path -Parent $fake))
        [IO.File]::WriteAllText($fake,'invalid')
        $d=(& $exe --diagnostico | Out-String) | ConvertFrom-Json
        if($d.ffmpeg -notlike '*bloqueada*' -or (Get-Item -LiteralPath $fake).Length -ne 7){throw 'Falha na rejeição de divergência'}
        "$a - SDK, FFmpeg, reutilização e recusa de arquivo inválido OK."
        foreach($file in $fake,$ff,$exe){Remove-Item -LiteralPath $file}
        foreach($file in Get-ChildItem -LiteralPath $test -Recurse -File -Filter '*.dll'){
            if($file.Name -in @('Rede.dll','dhnetsdk.dll')){Remove-Item -LiteralPath $file.FullName}
        }
        foreach($folder in Get-ChildItem -LiteralPath $test -Recurse -Directory | Sort-Object { $_.FullName.Length } -Descending){
            [IO.Directory]::Delete($folder.FullName)
        }
        [IO.Directory]::Delete($test)
    }
}finally{$env:LOCALAPPDATA=$old}
