$ErrorActionPreference='Stop'
Push-Location (Split-Path -Parent $PSScriptRoot)
try{
    foreach($arch in 'x64','x86'){
        $exe=Join-Path ([IO.Path]::GetTempPath()) ("BackupPilot-"+[guid]::NewGuid().ToString('N')+".exe")
        try{
            & "$env:windir\Microsoft.NET\Framework64\v4.0.30319\csc.exe" /nologo /codepage:65001 /nowarn:0649 /r:System.Security.dll /r:System.Windows.Forms.dll /r:System.Web.Extensions.dll /target:exe /main:BackupPilot "/platform:$arch" "/out:$exe" *.cs (Join-Path $PSScriptRoot 'Backup.cs')
            if($LASTEXITCODE){throw "Falha de compilação $arch"}
            Start-Sleep -Seconds 25
            & $exe
            if($LASTEXITCODE){throw "Falha no piloto $arch"}
        }finally{if(Test-Path -LiteralPath $exe){Remove-Item -LiteralPath $exe}}
    }
}finally{Pop-Location}
