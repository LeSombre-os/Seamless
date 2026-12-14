#Requires -Version 5.1
# Seamless — raccourcis Windows : Bureau + menu Démarrer, lancement sans console.
# Usage : powershell -ExecutionPolicy Bypass -File .\installer.ps1
# Si les dépendances manquent, setup.ps1 est lancé automatiquement avant.
# Codes retour : 0 raccourcis créés (même si le setup a échoué, message affiché)
#               1 fichier du projet manquant
$ErrorActionPreference = "Stop"
Set-Location -LiteralPath $PSScriptRoot
$root = $PSScriptRoot
$vbs = Join-Path $root "lancer.vbs"
if (-not (Test-Path -LiteralPath $vbs)) {
    Write-Host "lancer.vbs introuvable dans $root"
    exit 1
}
if (-not (Test-Path -LiteralPath (Join-Path $root "lancer.ps1"))) {
    Write-Host "lancer.ps1 introuvable dans $root"
    exit 1
}

$py = Join-Path $root ".venv\Scripts\python.exe"
$setup = Join-Path $root "setup.ps1"

function Test-Deps {
    if (-not (Test-Path -LiteralPath $py)) { return $false }
    $old = $ErrorActionPreference
    $ErrorActionPreference = "Continue"
    try {
        & $py -c "import fastapi, numpy, uvicorn, yt_dlp" 2>&1 | Out-Null
        if ($LASTEXITCODE -ne 0) { return $false }
        & $py -c "import sounddevice" 2>&1 | Out-Null
        return ($LASTEXITCODE -eq 0)
    } catch {
        return $false
    } finally {
        $ErrorActionPreference = $old
    }
}

if (-not (Test-Deps)) {
    Write-Host "dépendances manquantes — installation automatique avant de créer les raccourcis…"
    $psExe = "powershell.exe"
    try {
        $hostProc = Get-Process -Id $PID -ErrorAction Stop
        if ($hostProc.Path) { $psExe = $hostProc.Path }
    } catch { }
    & $psExe -NoProfile -ExecutionPolicy Bypass -File $setup -Quiet
    $rc = $LASTEXITCODE
    if ($rc -ne 0) {
        Write-Host ""
        Write-Host "installation incomplète (code $rc) — les raccourcis sont créés quand même."
        Write-Host "corrigez avec : powershell -ExecutionPolicy Bypass -File `"$setup`""
        Write-Host "diagnostic    : powershell -ExecutionPolicy Bypass -File `"$setup`" -Doctor"
        Write-Host "journal       : $(Join-Path $root 'data\install.log')"
    }
}

$icon = Join-Path $root "icon.ico"
$dossiers = @(
    [Environment]::GetFolderPath('Desktop'),
    [Environment]::GetFolderPath('Programs')
)
$shell = New-Object -ComObject WScript.Shell
foreach ($d in $dossiers) {
    if ([string]::IsNullOrEmpty($d)) { continue }
    New-Item -ItemType Directory -Force -Path $d | Out-Null
    $lnkPath = Join-Path $d "Seamless.lnk"
    $lnk = $shell.CreateShortcut($lnkPath)
    $lnk.TargetPath = Join-Path $env:SystemRoot "System32\wscript.exe"
    $lnk.Arguments = "`"$vbs`""
    $lnk.WorkingDirectory = $root
    if (Test-Path -LiteralPath $icon) { $lnk.IconLocation = "$icon,0" }
    $lnk.Description = "DJ de soirée autonome"
    $lnk.Save()
    Write-Host "raccourci : $lnkPath"
}
Write-Host "terminé — Seamless est sur le Bureau et dans le menu Démarrer (sans fenêtre au lancement)."
Write-Host "désinstallation : supprimer les raccourcis ci-dessus."
exit 0
