param(
    [ValidatePattern('^[a-z0-9][a-z0-9-]*$')]
    [string]$Case
)

$ErrorActionPreference = 'Stop'
$root = Join-Path $PSScriptRoot 'tests\validation_projects'

if (-not $Case) {
    Get-ChildItem -LiteralPath $root -Directory |
        Where-Object { Test-Path -LiteralPath (Join-Path $_.FullName 'modproject.json') -PathType Leaf } |
        Select-Object -ExpandProperty Name
    return
}

$source = Join-Path (Join-Path $root $Case) 'modproject.json'
if (-not (Test-Path -LiteralPath $source -PathType Leaf)) {
    throw "Scenario inconnu : $Case. Lance validation.ps1 sans argument pour la liste."
}

$folder = Join-Path ([System.IO.Path]::GetTempPath()) ("Visionary-validation-$Case-" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $folder | Out-Null
$project = Join-Path $folder 'modproject.json'
Copy-Item -LiteralPath $source -Destination $project
if ((Get-FileHash -LiteralPath $source -Algorithm SHA256).Hash -ne (Get-FileHash -LiteralPath $project -Algorithm SHA256).Hash) {
    throw 'La copie du projet ne correspond pas au fichier de reference.'
}
Write-Output $project
