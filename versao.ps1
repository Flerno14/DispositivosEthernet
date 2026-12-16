param([Parameter(Mandatory)][ValidateSet('patch','minor','major')][string]$Tipo)
$ErrorActionPreference = 'Stop'
$manifest = Join-Path $PSScriptRoot 'Cargo.toml'
$lock = Join-Path $PSScriptRoot 'Cargo.lock'
$toml = [IO.File]::ReadAllText($manifest)
$locked = [IO.File]::ReadAllText($lock)
$pattern = [regex]'(?m)(?<=^name = "ethernet"\r?\nversion = ")\d+\.\d+\.\d+(?="\r?$)'
$matchesToml = $pattern.Matches($toml)
$matchesLock = $pattern.Matches($locked)
if ($matchesToml.Count -ne 1 -or $matchesLock.Count -ne 1 -or $matchesToml[0].Value -ne $matchesLock[0].Value) {
    throw 'Confira a versao de ethernet em Cargo.toml e Cargo.lock.'
}
$v = [version]$matchesToml[0].Value
$next = switch ($Tipo) {
    patch { "$($v.Major).$($v.Minor).$($v.Build + 1)" }
    minor { "$($v.Major).$($v.Minor + 1).0" }
    major { "$($v.Major + 1).0.0" }
}
[IO.File]::WriteAllText($manifest, $pattern.Replace($toml, $next))
try {
    [IO.File]::WriteAllText($lock, $pattern.Replace($locked, $next))
} catch {
    [IO.File]::WriteAllText($manifest, $toml)
    throw
}
"$v -> $next"
