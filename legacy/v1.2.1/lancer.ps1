#Requires -Version 5.1
# Seamless — lance le serveur en arrière-plan et ouvre l'UI (Windows).
# Usage : .\lancer.ps1 [-Port 8092] [-Setup] [-Doctor]
#
# Si les imports manquent (ou si .venv est absent), setup.ps1 est lancé
# automatiquement (une fois), puis le contrôle est refait — aucune commande pip
# à copier dans le cas standard. En cas d'échec, le diagnostic de setup s'affiche.
# Codes retour : 0 ok / déjà lancé · 2 Python · 3 venv · 4 pip · 5 système
#               6 post-check · 1 lancement impossible (serveur muet, pid vivant)
[CmdletBinding()]
param(
    [int]$Port = 8092,
    [switch]$Setup,
    [switch]$Doctor
)
$ErrorActionPreference = "Stop"
Set-Location -LiteralPath $PSScriptRoot
$env:PYTHONUTF8 = "1"

$Root = $PSScriptRoot
$Py = Join-Path $Root ".venv\Scripts\python.exe"
$SetupScript = Join-Path $Root "setup.ps1"
$LogFile = Join-Path $Root "data\install.log"

# hôte PowerShell courant (powershell.exe ou pwsh.exe) pour lancer setup.ps1
# dans un processus séparé : un `exit` du setup ne tue pas le lanceur.
$psExe = "powershell.exe"
try {
    $hostProc = Get-Process -Id $PID -ErrorAction Stop
    if ($hostProc.Path) { $psExe = $hostProc.Path }
} catch { }

if ($Doctor) {
    & $psExe -NoProfile -ExecutionPolicy Bypass -File $SetupScript -Doctor
    exit $LASTEXITCODE
}

New-Item -ItemType Directory -Force -Path "data" | Out-Null

function Test-Deps {
    if (-not (Test-Path -LiteralPath $Py)) { return $false }
    $old = $ErrorActionPreference
    $ErrorActionPreference = "Continue"
    try {
        & $Py -c "import fastapi, numpy, uvicorn, yt_dlp" 2>&1 | Out-Null
        if ($LASTEXITCODE -ne 0) { return $false }
        & $Py -c "import sounddevice" 2>&1 | Out-Null
        return ($LASTEXITCODE -eq 0)
    } catch {
        return $false
    } finally {
        $ErrorActionPreference = $old
    }
}

$needSetup = $Setup -or -not (Test-Deps)
if ($needSetup) {
    Write-Host "dépendances manquantes — installation automatique (une fois)…"
    $setupArgs = @("-NoProfile", "-ExecutionPolicy", "Bypass", "-File", $SetupScript)
    if (-not $Setup) { $setupArgs += "-Quiet" }
    & $psExe @setupArgs
    $rc = $LASTEXITCODE
    if ($rc -ne 0) {
        Write-Host ""
        Write-Host "installation automatique interrompue (code $rc) — rien n'a été lancé."
        switch ($rc) {
            2 { Write-Host "Python 3.10+ introuvable — winget install Python.Python.3.12 (puis rouvrez le terminal)" }
            3 { Write-Host "création du venv impossible — voir le message ci-dessus" }
            4 { Write-Host "pip a échoué — journal : $LogFile" }
            5 { Write-Host "dépendance système manquante — ffmpeg : winget install Gyan.FFmpeg" }
            6 { Write-Host "vérification post-install échouée — .\setup.ps1 -Doctor" }
            default { Write-Host "diagnostic : .\setup.ps1 -Doctor" }
        }
        Write-Host "diagnostic complet : powershell -ExecutionPolicy Bypass -File `"$SetupScript`""
        exit $rc
    }
    if (-not (Test-Deps)) {
        Write-Host "installation terminée mais les modules ne s'importent pas — .\setup.ps1 -Doctor"
        exit 6
    }
}

$pidFile = Join-Path $PSScriptRoot "data\server.pid"
if (Test-Path $pidFile) {
    $old = "$(Get-Content $pidFile -ErrorAction SilentlyContinue | Select-Object -First 1)".Trim()
    $oldAlive = $old -match '^\d+$' -and (Get-Process -Id ([int]$old) -ErrorAction SilentlyContinue)
    if ($oldAlive) {
        $cmd = $null
        try { $cmd = (Get-CimInstance Win32_Process -Filter "ProcessId = $old").CommandLine } catch { }
        if ($cmd -match "-m\s+app\.server") {
            $runPort = 8092        # sans --port, app.server écoute 8092
            if ($cmd -match "--port\s+(\d+)") { $runPort = [int]$Matches[1] }
            $url = "http://127.0.0.1:$runPort"
            try {
                Invoke-WebRequest -Uri "$url/api/state" -UseBasicParsing -TimeoutSec 2 | Out-Null
            } catch {
                Write-Host "pid $old (app.server) mais /api/state muet sur $runPort — arrêtez-le : .\stop.ps1"
                exit 1
            }
            Write-Host "déjà lancé (pid $old) — $url/"
            Start-Process "$url/" -ErrorAction SilentlyContinue
            exit 0
        }
        if (-not $cmd -and (Get-Process -Id ([int]$old) -ErrorAction SilentlyContinue)) {
            Write-Host "pid $old vivant mais cmdline illisible — arrêtez-le ou supprimez data\server.pid"
            exit 1
        }
    }
    Remove-Item $pidFile -Force -ErrorAction SilentlyContinue
}

# Seamless répond déjà sur ce port alors que le pid file est absent/obsolète :
# lancer une 2e instance échouerait sur le bind, mais /api/state répondrait pour
# l'ancienne -> « en ligne » mensonger et pid file pointant sur un process mort.
$url = "http://127.0.0.1:$Port"
try {
    Invoke-WebRequest -Uri "$url/api/state" -UseBasicParsing -TimeoutSec 2 | Out-Null
    Write-Host "Seamless répond déjà sur $Port sans pid file valide — arrêtez-le (puis relancez) ou changez de port"
    exit 1
} catch { }

$p = Start-Process -FilePath $Py -ArgumentList "-m", "app.server", "--port", "$Port" `
    -WorkingDirectory $PSScriptRoot -WindowStyle Hidden -PassThru `
    -RedirectStandardOutput (Join-Path $PSScriptRoot "data\server.log") `
    -RedirectStandardError (Join-Path $PSScriptRoot "data\server.err.log")
$p.Id | Out-File -Encoding ascii $pidFile

$ok = $false
for ($i = 0; $i -lt 60; $i++) {
    try {
        $r = Invoke-WebRequest -Uri "$url/api/state" -UseBasicParsing -TimeoutSec 2
        if ($r.StatusCode -eq 200) { $ok = $true; break }
    } catch { }
    if ($p.HasExited) { break }
    Start-Sleep -Milliseconds 250
}
if (-not $ok) {
    Write-Host "serveur non joignable après 15 s — journal :"
    Get-Content (Join-Path $PSScriptRoot "data\server.log") -Tail 8 -Encoding UTF8 -ErrorAction SilentlyContinue
    Get-Content (Join-Path $PSScriptRoot "data\server.err.log") -Tail 8 -Encoding UTF8 -ErrorAction SilentlyContinue
    Stop-Process -Id $p.Id -ErrorAction SilentlyContinue
    Remove-Item $pidFile -Force -ErrorAction SilentlyContinue
    exit 1
}
Start-Process "$url/" -ErrorAction SilentlyContinue
Write-Host "Seamless en ligne : $url/ (pid $($p.Id))"
