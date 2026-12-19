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
$sha256 = [System.Security.Cryptography.SHA256]::Create()
try {
    $sourceHash = [System.BitConverter]::ToString($sha256.ComputeHash([System.IO.File]::ReadAllBytes($source)))
    $projectHash = [System.BitConverter]::ToString($sha256.ComputeHash([System.IO.File]::ReadAllBytes($project)))
    if ($sourceHash -ne $projectHash) {
        throw 'La copie du projet ne correspond pas au fichier de reference.'
    }
} finally {
    $sha256.Dispose()
}
Write-Output $project
