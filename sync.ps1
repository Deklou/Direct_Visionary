# Synchronisation locale apres fusion de la PR (sans compilation ni deploiement).
$ErrorActionPreference = 'Stop'

function Invoke-Git {
    & git @args
    if ($LASTEXITCODE -ne 0) {
        throw "Echec de git $($args -join ' ') (code $LASTEXITCODE)."
    }
}

function Test-GitAncestor([string]$older, [string]$newer) {
    & git merge-base --is-ancestor $older $newer
    switch ($LASTEXITCODE) {
        0 { return $true }
        1 { return $false }
        default { throw 'Impossible de comparer les commits.' }
    }
}

function Get-LocalChanges {
    @(Invoke-Git status --porcelain=v1 --untracked-files=normal --ignore-submodules=none)
}

$backup = $null
Push-Location $PSScriptRoot
try {
    $branch = [string](Invoke-Git branch --show-current)
    if (-not $branch) { throw 'HEAD detache : synchronisation annulee.' }

    foreach ($state in @('MERGE_HEAD', 'CHERRY_PICK_HEAD', 'REVERT_HEAD', 'rebase-merge', 'rebase-apply', 'sequencer', 'BISECT_START')) {
        $path = Invoke-Git rev-parse --git-path $state
        if (Test-Path -LiteralPath $path) {
            throw "Operation Git en cours ($state) : synchronisation annulee."
        }
    }

    $changes = @(Get-LocalChanges)
    if ($changes | Where-Object { $_ -cne ' M dev.ps1' }) {
        throw 'Modifications locales inattendues : seul dev.ps1 modifie et non indexe est autorise.'
    }

    Invoke-Git fetch origin --prune
    $remote = Invoke-Git rev-parse --verify refs/remotes/origin/main
    $head = Invoke-Git rev-parse HEAD
    $hasMain = [bool](Invoke-Git branch --list main)

    if ($hasMain -and -not (Test-GitAncestor 'refs/heads/main' $remote)) {
        throw 'main local contient des commits absents de origin/main : aucune mise a jour forcee.'
    }

    if ($branch -cne 'main' -and -not (Test-GitAncestor $head $remote)) {
        # Une fusion squash peut produire un autre commit avec exactement le meme arbre.
        $headTree = Invoke-Git rev-parse 'HEAD^{tree}'
        $remoteTree = Invoke-Git rev-parse "$remote^{tree}"
        if ($headTree -ne $remoteTree) {
            throw 'Integration de la branche non confirmee dans origin/main : synchronisation annulee.'
        }
    }

    if ($branch -ceq 'main' -and $head -eq $remote) {
        Write-Host 'main est deja a jour.'
        Invoke-Git status --short --branch
        return
    }

    if ($changes.Count -gt 0) {
        $label = "sync dev.ps1 $([guid]::NewGuid().ToString('N'))"
        Invoke-Git stash push -m $label '--' 'dev.ps1'
        $backup = Invoke-Git rev-parse --verify refs/stash
        Write-Host "Sauvegarde dev.ps1 : $backup"
        if (@(Get-LocalChanges).Count -ne 0) {
            throw 'Le dossier de travail n''est pas propre apres la sauvegarde.'
        }
    }

    if ($branch -cne 'main') {
        if ($hasMain) {
            Invoke-Git switch --no-overwrite-ignore --no-guess main
        } else {
            Invoke-Git switch --no-overwrite-ignore --track origin/main
        }
    }

    Invoke-Git merge --ff-only --no-autostash --no-overwrite-ignore $remote

    if ($backup) {
        Invoke-Git stash apply $backup
    }

    if ((Invoke-Git rev-parse HEAD) -ne $remote -or (Invoke-Git branch --show-current) -cne 'main') {
        throw 'Verification finale de main en echec.'
    }
    if (@(Get-LocalChanges) | Where-Object { $_ -cne ' M dev.ps1' }) {
        throw 'Modifications locales inattendues apres synchronisation.'
    }

    Write-Host 'Synchronisation terminee. Aucun build ni deploiement effectue.'
    Invoke-Git status --short --branch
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
