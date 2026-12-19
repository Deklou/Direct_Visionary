param(
    [Parameter(Mandatory = $true)]
    [ValidatePattern('^test/[A-Za-z0-9][A-Za-z0-9._/-]*$')]
    [string]$Branch,
    [Parameter(Mandatory = $true)]
    [ValidatePattern('^[0-9a-fA-F]{40}$')]
    [string]$Commit,
    [ValidateSet('Prepare', 'Editor', 'Plugin', 'All')]
    [string]$Mode = 'Prepare'
)

$ErrorActionPreference = 'Stop'

function Invoke-Git {
    & git @args
    if ($LASTEXITCODE -ne 0) {
        throw "Echec de git $($args -join ' ') (code $LASTEXITCODE)."
    }
}

function Assert-Ancestor([string]$older, [string]$newer) {
    & git merge-base --is-ancestor $older $newer
    if ($LASTEXITCODE -ne 0) {
        throw "Historique non compatible : $older -> $newer. Aucun reset."
    }
}

function Get-LocalChanges {
    @(Invoke-Git status --porcelain=v1 --untracked-files=normal --ignore-submodules=none)
}

$backup = $null
Push-Location $PSScriptRoot
try {
    Invoke-Git check-ref-format "refs/heads/$Branch"
    $current = [string](Invoke-Git branch --show-current)
    if ($current -cne 'main' -and $current -cne $Branch) {
        throw "Branche locale '$current' : reviens sur main avec sync.ps1 avant de changer de test."
    }
    foreach ($state in @('MERGE_HEAD', 'CHERRY_PICK_HEAD', 'REVERT_HEAD', 'rebase-merge', 'rebase-apply', 'sequencer', 'BISECT_START')) {
        $path = Invoke-Git rev-parse --git-path $state
        if (Test-Path -LiteralPath $path) {
            throw "Operation Git en cours ($state)."
        }
    }

    $changes = @(Get-LocalChanges)
    if ($changes | Where-Object { $_ -cne ' M dev.ps1' }) {
        throw 'Modifications locales inattendues : seul dev.ps1 modifie et non indexe est autorise.'
    }

    Invoke-Git fetch origin --prune
    $remote = Invoke-Git rev-parse --verify "refs/remotes/origin/$Branch"
    if ($remote -ne $Commit) {
        throw "Commit distant different du commit demande : $remote. Aucun changement de branche."
    }

    if ($current -ceq 'main') {
        Assert-Ancestor 'refs/heads/main' 'refs/remotes/origin/main'
    }
    $hasBranch = [bool](Invoke-Git branch --list $Branch)
    if ($hasBranch) {
        Assert-Ancestor "refs/heads/$Branch" $remote
    }

    $head = Invoke-Git rev-parse HEAD
    if ($current -cne $Branch -or $head -ne $remote) {
        if ($changes.Count -gt 0) {
            $label = "test dev.ps1 $([guid]::NewGuid().ToString('N'))"
            Invoke-Git stash push -m $label '--' 'dev.ps1'
            $backup = Invoke-Git rev-parse --verify refs/stash
            Write-Host "Sauvegarde dev.ps1 : $backup"
            if (@(Get-LocalChanges).Count -ne 0) {
                throw 'Dossier de travail non propre apres sauvegarde.'
            }
        }
        if ($current -cne $Branch) {
            if ($hasBranch) {
                Invoke-Git switch --no-overwrite-ignore --no-guess $Branch
            } else {
                Invoke-Git switch --no-overwrite-ignore --track "origin/$Branch"
            }
        }
        Invoke-Git merge --ff-only --no-autostash --no-overwrite-ignore $remote
        if ($backup) {
            Invoke-Git stash apply $backup
        }
    }

    if ((Invoke-Git rev-parse HEAD) -ne $remote -or (Invoke-Git branch --show-current) -cne $Branch) {
        throw 'Verification finale de la branche en echec.'
    }
    if (@(Get-LocalChanges) | Where-Object { $_ -cne ' M dev.ps1' }) {
        throw 'Modifications locales inattendues : aucun build lance.'
    }

    Write-Host "Test : $Branch ($remote), mode $Mode"
    Invoke-Git status --short --branch
    if ($Mode -eq 'Prepare') {
        Write-Host 'Branche prete. Aucun build ni deploiement effectue.'
        return
    }

    & (Join-Path $PSScriptRoot 'dev.ps1') -Action $Mode
}
catch {
    if ($backup) {
        Write-Warning "Sauvegarde dev.ps1 conservee : $backup. Ne pas la supprimer."
    }
    throw
}
finally {
    Pop-Location
}
