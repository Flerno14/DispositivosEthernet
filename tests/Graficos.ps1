param([switch]$Completo)
$ErrorActionPreference = 'Stop'
$hashes = @{x64='HASH64';x86='HASH86'}
$log = Join-Path $PSScriptRoot ("Diagnostico-Servidor-6.23.0-" + (Get-Date -Format yyyyMMdd-HHmmss) + ".txt")
function Write-ResultLine([string]$Line) {
    $Line | Out-File -FilePath $log -Append -Encoding utf8
    Write-Host $Line
}
Write-ResultLine ("Windows " + [Environment]::OSVersion.Version + " | Sessao " + $env:SESSIONNAME)
$failed = 0
$count = 0
foreach ($arch in 'x64','x86') {
    if ($arch -eq 'x64' -and ![Environment]::Is64BitOperatingSystem) {continue}
    $file = Join-Path $PSScriptRoot "DispositivosEthernet-6.23.0-$arch.exe"
    if (!(Test-Path -LiteralPath $file)) {continue}
    if ((Get-FileHash -LiteralPath $file).Hash -ne $hashes[$arch]) {throw "Hash divergente $arch"}
    $modes = @('','--software')
    if ($Completo) {$modes += '--simular-sem-gpu','--directx'}
    foreach ($mode in $modes) {
        $count++
        $p = New-Object System.Diagnostics.Process
        $p.StartInfo.FileName = $file
        $p.StartInfo.Arguments = "--teste-grafico $mode"
        $p.StartInfo.UseShellExecute = $false
        $p.StartInfo.RedirectStandardOutput = $true
        $p.StartInfo.StandardOutputEncoding = [Text.Encoding]::UTF8
        try {
            [void]$p.Start()
            $read = $p.StandardOutput.ReadToEndAsync()
            if (!$p.WaitForExit(45000)) {
                $p.Kill()
                throw 'Tempo de teste excedido'
            }
            $line = $read.Result.Trim()
            Write-ResultLine "$arch $mode | codigo $($p.ExitCode) | $line"
            $data = $line | ConvertFrom-Json
            if ($p.ExitCode -ne 0 -or !$data.ok -or "x$($data.bits)" -ne $arch -and !($arch -eq 'x86' -and $data.bits -eq 32)) {throw 'Quadro nao validado'}
            if ($mode -eq '--simular-sem-gpu' -and !$data.fallback) {throw 'Sem troca de renderizador'}
            if ($mode -in '--simular-sem-gpu','--software' -and $data.renderer -notmatch 'WARP') {throw 'Sem WARP'}
        } catch {
            $failed++
            Write-ResultLine "$arch $mode | $($_.Exception.Message)"
        } finally {$p.Dispose()}
    }
}
if (!$count) {throw 'Extraia os executaveis junto com este script.'}
Write-ResultLine "Testes $count | Falhas $failed"
if ($failed) {throw "Consulte $log"}
