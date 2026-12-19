param(
    [ValidatePattern('^[a-z0-9][a-z0-9-]*$')]
    [string]$Case,
    [string]$OutputRoot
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

if (-not $OutputRoot) {
    $desktop = [System.Environment]::GetFolderPath([System.Environment+SpecialFolder]::DesktopDirectory)
    if (-not $desktop -or -not (Test-Path -LiteralPath $desktop -PathType Container)) {
        throw 'Bureau introuvable. Utilise -OutputRoot pour choisir un dossier.'
    }
    $OutputRoot = Join-Path $desktop 'Visionary_Validation'
}

New-Item -ItemType Directory -Path $OutputRoot -Force | Out-Null
$OutputRoot = (Resolve-Path -LiteralPath $OutputRoot).ProviderPath
$folder = Join-Path $OutputRoot $Case
$number = 2
while (Test-Path -LiteralPath $folder) {
    $folder = Join-Path $OutputRoot "$Case-$number"
    $number++
}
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
