#Requires -Version 5.1
<#
Seamless — installation / réparation de l'environnement Python (Windows).

  .\setup.ps1              .venv + dépendances Python, vérifie ffmpeg
  .\setup.ps1 -WithAsr     ajoute faster-whisper (~200 Mo, optionnel : Seamless
                           n'utilise PAS l'ASR en lecture)
  .\setup.ps1 -System      installe ffmpeg via winget si absent
  .\setup.ps1 -Doctor      rapport OK/FAIL, ne modifie rien ; exit 1 si un
                           élément indispensable manque
  .\setup.ps1 -Repair      supprime puis recrée .venv
  .\setup.ps1 -Quiet       silencieux sauf erreurs (utilisé par lancer.ps1)

Codes retour : 0 ok · 2 Python absent/trop ancien · 3 venv · 4 pip
              5 dépendance système (ffmpeg, sounddevice/PortAudio)
              6 vérification post-install
Journal : data\install.log (ajouté, jamais réécrit).
#>
[CmdletBinding()]
param(
    [switch]$WithAsr,
    [switch]$System,
    [switch]$Doctor,
    [switch]$Repair,
    [switch]$Quiet
)

$ErrorActionPreference = "Stop"
Set-Location -LiteralPath $PSScriptRoot
$env:PYTHONUTF8 = "1"
$env:PIP_DISABLE_PIP_VERSION_CHECK = "1"

$Root = $PSScriptRoot
$Venv = Join-Path $Root ".venv"
$Py = Join-Path $Venv "Scripts\python.exe"
$VenvCfg = Join-Path $Venv "pyvenv.cfg"
$LogDir = Join-Path $Root "data"
$LogFile = Join-Path $LogDir "install.log"
$Req = Join-Path $Root "requirements.txt"
if ($WithAsr) { $Req = Join-Path $Root "requirements-asr.txt" }

function Write-Say([string]$Message) {
    if (-not $Quiet) { Write-Host $Message }
}

function Write-Warn([string]$Message) {
    Write-Host $Message -ForegroundColor Yellow
}

function Write-InstallLog([string]$Message) {
    if ($Doctor) { return }
    try {
        if (-not (Test-Path -LiteralPath $LogDir)) {
            New-Item -ItemType Directory -Force -Path $LogDir | Out-Null
        }
        $line = "[{0}] {1}" -f (Get-Date -Format "yyyy-MM-dd HH:mm:ss"), $Message
        Add-Content -LiteralPath $LogFile -Value $line -Encoding UTF8
    } catch { }
}

# Exécute un programme natif sans que ses erreurs (stderr) ne lèvent une
# exception sous $ErrorActionPreference = "Stop" (piège classique PS 5.1).
function Invoke-Quiet {
    param(
        [Parameter(Mandatory = $true)][string]$Exe,
        [string[]]$Arguments = @()
    )
    $old = $ErrorActionPreference
    $ErrorActionPreference = "Continue"
    try {
        $out = & $Exe @Arguments 2>&1
        $code = $LASTEXITCODE
        if ($null -eq $code) { $code = 0 }
        $text = ($out | Out-String).Trim()
        return [pscustomobject]@{ Code = [int]$code; Output = $text }
    } catch {
        return [pscustomobject]@{ Code = 1; Output = "$_" }
    } finally {
        $ErrorActionPreference = $old
    }
}

function Get-PythonCandidates {
    $list = @()
    foreach ($v in @("3.12", "3.11", "3.10", "3")) {
        $list += [pscustomobject]@{ Exe = "py"; Args = @("-$v") }
    }
    $list += [pscustomobject]@{ Exe = "python"; Args = @() }
    $list += [pscustomobject]@{ Exe = "python3"; Args = @() }
    return $list
}

function Resolve-Python {
    foreach ($c in Get-PythonCandidates) {
        if (-not (Get-Command $c.Exe -ErrorAction SilentlyContinue)) { continue }
        $probe = @($c.Args) + @("-c", 'import sys; print("%d.%d.%d" % sys.version_info[:3])')
        $r = Invoke-Quiet -Exe $c.Exe -Arguments $probe
        if ($r.Code -ne 0) { continue }
        if ($r.Output -match '(\d+)\.(\d+)\.(\d+)') {
            $ver = "$($Matches[1]).$($Matches[2]).$($Matches[3])"
            if ([version]$ver -ge [version]"3.10") {
                return [pscustomobject]@{ Exe = $c.Exe; Args = $c.Args; Version = $ver }
            }
        }
    }
    return $null
}

function Test-Venv {
    if (-not (Test-Path -LiteralPath $Py)) { return $false }
    if (-not (Test-Path -LiteralPath $VenvCfg)) { return $false }
    $r = Invoke-Quiet -Exe $Py -Arguments @("-c", "import sys")
    return ($r.Code -eq 0)
}

function Remove-Venv {
    try {
        Remove-Item -LiteralPath $Venv -Recurse -Force -ErrorAction Stop
        return $true
    } catch {
        return $false
    }
}

function New-Venv([object]$Python) {
    $venvArgs = @($Python.Args) + @("-m", "venv", $Venv)
    $null = Invoke-Quiet -Exe $Python.Exe -Arguments $venvArgs
    return (Test-Venv)
}

function Test-Imports {
    $code = 'import importlib.util as u; print(" ".join(m for m in ("fastapi","numpy","uvicorn","yt_dlp") if u.find_spec(m) is None))'
    $r = Invoke-Quiet -Exe $Py -Arguments @("-c", $code)
    if ($r.Code -ne 0) { return @("fastapi", "numpy", "uvicorn", "yt_dlp") }
    if ([string]::IsNullOrWhiteSpace($r.Output)) { return @() }
    return @($r.Output -split '\s+')
}

function Test-SoundDevice {
    $r = Invoke-Quiet -Exe $Py -Arguments @("-c", "import sounddevice")
    return ($r.Code -eq 0)
}

function Invoke-PipInstall {
    $outFile = Join-Path $env:TEMP ("seamless-pip-{0}.out.log" -f $PID)
    $errFile = Join-Path $env:TEMP ("seamless-pip-{0}.err.log" -f $PID)
    # Start-Process joint les arguments sans les quoter : la liste des
    # requirements (chemin avec espaces/accents) est quotée explicitement.
    $pipArgs = @("-m", "pip", "install", "--retries", "5", "--timeout", "60",
                 "--disable-pip-version-check", "-r", "`"$Req`"")
    try {
        $p = Start-Process -FilePath $Py -ArgumentList $pipArgs -WindowStyle Hidden -Wait -PassThru `
            -RedirectStandardOutput $outFile -RedirectStandardError $errFile
        $out = ""
        $err = ""
        if (Test-Path -LiteralPath $outFile) {
            $out = (Get-Content -LiteralPath $outFile -Encoding UTF8 -ErrorAction SilentlyContinue | Out-String)
        }
        if (Test-Path -LiteralPath $errFile) {
            $err = (Get-Content -LiteralPath $errFile -Encoding UTF8 -ErrorAction SilentlyContinue | Out-String)
        }
        return [pscustomobject]@{ Code = [int]$p.ExitCode; Output = $out; Error = $err }
    } finally {
        Remove-Item -LiteralPath $outFile, $errFile -Force -ErrorAction SilentlyContinue
    }
}

function Show-PipFailure([object]$Result) {
    $all = "$($Result.Output)`n$($Result.Error)"
    Write-Warn ""
    Write-Warn ("pip install a échoué (code {0}). Causes probables :" -f $Result.Code)
    if ($all -match 'SSL|certificate|CERTIFICATE_VERIFY_FAILED') {
        Write-Warn "  • TLS/certificats — proxy d'entreprise ou antivirus HTTPS :"
        Write-Warn "    `$env:HTTPS_PROXY = 'http://proxy:port'  (ou --trusted-host pypi.org --trusted-host files.pythonhosted.org)"
    }
    if ($all -match 'ProxyError|proxy|407') {
        Write-Warn "  • proxy : définissez `$env:HTTPS_PROXY / `$env:HTTP_PROXY (et NO_PROXY si besoin)"
    }
    if ($all -match 'Permission denied|Access is denied|Errno 13|Read-only') {
        Write-Warn "  • permissions : dossier du projet accessible en écriture, antivirus qui bloque .venv"
    }
    if ($all -match 'No space left|disk full') {
        Write-Warn "  • espace disque insuffisant (Get-PSDrive)"
    }
    if ($all -match 'Could not find a version|No matching distribution') {
        Write-Warn "  • aucune version compatible avec ce Python — Python 3.12 est recommandé"
    }
    if ($all -match 'name resolution|NewConnectionError|ConnectTimeout|Read timed out|getaddrinfo|Network is unreachable') {
        Write-Warn "  • réseau/DNS : vérifiez la connexion (pare-feu, VPN, proxy)"
    }
    Write-Warn "  • réseau/proxy/TLS, permissions du dossier, espace disque"
    Write-Warn ""
    Write-Warn "20 dernières lignes ($LogFile) :"
    $tail = @()
    if (-not [string]::IsNullOrWhiteSpace($Result.Error)) { $tail += ($Result.Error -split "`r?`n") }
    if (-not [string]::IsNullOrWhiteSpace($Result.Output)) { $tail += ($Result.Output -split "`r?`n") }
    $tail = @($tail | Where-Object { $_ -ne "" })
    if ($tail.Count -gt 0) {
        $tail | Select-Object -Last 20 | ForEach-Object { Write-Warn "  $_" }
    } else {
        Write-Warn "  (sortie pip vide)"
    }
    Write-Warn ""
    Write-Warn "commande manuelle exacte :"
    Write-Warn ("  `"{0}`" -m pip install --retries 5 --timeout 60 -r `"{1}`"" -f $Py, $Req)
    Write-Warn "puis relancez : .\lancer.ps1   (diagnostic : .\setup.ps1 -Doctor)"
    Write-InstallLog ("échec pip (code {0})" -f $Result.Code)
    exit 4
}

function Get-MissingFfmpeg {
    return @(@("ffmpeg", "ffprobe") | Where-Object { -not (Get-Command $_ -ErrorAction SilentlyContinue) })
}

function Invoke-Doctor {
    $fail = 0
    Write-Host "Seamless — diagnostic (aucune modification)"
    Write-Host ("OS       : {0}" -f [System.Environment]::OSVersion.VersionString)

    $sys = Resolve-Python
    if ($null -ne $sys) {
        Write-Host ("[OK]   Python   {0} ({1})" -f $sys.Version, $sys.Exe)
    } else {
        Write-Host "[FAIL] Python   3.10+ introuvable — winget install Python.Python.3.12"
        $fail++
    }

    if (Test-Venv) {
        Write-Host ("[OK]   venv     {0}" -f $Venv)
        $missing = Test-Imports
        if ($missing.Count -eq 0) {
            Write-Host "[OK]   imports  fastapi numpy uvicorn yt_dlp"
        } else {
            Write-Host ("[FAIL] imports  manquants : {0} — .\setup.ps1" -f ($missing -join " "))
            $fail++
        }
        if (Test-SoundDevice) {
            Write-Host "[OK]   sounddevice"
        } else {
            Write-Host "[FAIL] sounddevice absent — .\setup.ps1 (PortAudio inclus dans la wheel)"
            $fail++
        }
    } else {
        Write-Host "[FAIL] venv     absent/cassé — .\setup.ps1"
        Write-Host "[FAIL] imports  non vérifiables (pas de .venv)"
        Write-Host "[FAIL] sounddevice non vérifiable (pas de .venv)"
        $fail = $fail + 3
    }

    foreach ($b in @("ffmpeg", "ffprobe")) {
        $cmd = Get-Command $b -ErrorAction SilentlyContinue
        if ($null -ne $cmd) {
            Write-Host ("[OK]   {0,-8} {1}" -f $b, $cmd.Source)
        } else {
            Write-Host ("[FAIL] {0,-8} absent — winget install Gyan.FFmpeg" -f $b)
            $fail++
        }
    }

    if ($fail -eq 0) {
        Write-Host ""
        Write-Host "Tout est en place — lancez : .\lancer.ps1"
        return 0
    }
    Write-Host ""
    Write-Host ("{0} problème(s) — corrigez puis relancez .\setup.ps1" -f $fail)
    return 1
}

# ---------------------------------------------------------------------------
# --doctor : ne modifie rien
# ---------------------------------------------------------------------------
if ($Doctor) {
    exit (Invoke-Doctor)
}

# ---------------------------------------------------------------------------
# installation
# ---------------------------------------------------------------------------
Write-Say "Seamless — installation"
Write-InstallLog ("=== setup.ps1 (WithAsr={0} System={1} Repair={2}) ===" -f $WithAsr, $System, $Repair)

if (-not (Test-Path -LiteralPath $Req)) {
    Write-Warn "fichier introuvable : $Req — projet incomplet (requirements requis)."
    Write-InstallLog "échec : $Req introuvable"
    exit 4
}

$python = Resolve-Python
if ($null -eq $python) {
    Write-Warn "Python 3.10+ introuvable."
    Write-Warn "  installation : winget install Python.Python.3.12"
    Write-Warn "  puis rouvrez le terminal et relancez : .\setup.ps1"
    Write-InstallLog "échec : Python 3.10+ introuvable"
    exit 2
}
Write-Say ("Python : {0} ({1})" -f $python.Version, $python.Exe)
Write-InstallLog ("python={0} version={1}" -f $python.Exe, $python.Version)

if ($Repair -and (Test-Path -LiteralPath $Venv)) {
    Write-Say "réparation : suppression de .venv…"
    Write-InstallLog "repair : suppression .venv"
    if (-not (Remove-Venv)) {
        Write-Warn "suppression de .venv impossible (un serveur Seamless tourne peut-être)."
        Write-Warn "  arrêtez-le (.\\stop.ps1) puis relancez : .\setup.ps1 -Repair"
        exit 3
    }
}
if ((Test-Path -LiteralPath $Venv) -and -not (Test-Venv)) {
    Write-Say ".venv incomplet/cassé — recréation…"
    Write-InstallLog "venv cassé : recréation"
    if (-not (Remove-Venv)) {
        Write-Warn "suppression de .venv impossible (fichiers verrouillés par un processus)."
        Write-Warn "  arrêtez Seamless puis relancez : .\setup.ps1 -Repair"
        exit 3
    }
}

if (-not (Test-Venv)) {
    Write-Say "création de .venv…"
    Write-InstallLog ("venv : {0} -m venv {1}" -f $python.Exe, $Venv)
    if (-not (New-Venv $python)) {
        Write-Warn "création du venv impossible — cause probable : installation Python incomplète,"
        Write-Warn "antivirus, permissions ou espace disque insuffisant."
        Write-Warn "  commande : winget install Python.Python.3.12"
        Write-Warn "  puis     : rouvrez le terminal, supprimez .venv et relancez .\setup.ps1"
        Write-Warn "  journal  : $LogFile"
        Write-InstallLog "échec : création venv"
        exit 3
    }
}

$pipCheck = Invoke-Quiet -Exe $Py -Arguments @("-m", "pip", "--version")
if ($pipCheck.Code -ne 0) {
    Write-Say "pip absent du venv — ensurepip…"
    Write-InstallLog "pip absent : ensurepip"
    $null = Invoke-Quiet -Exe $Py -Arguments @("-m", "ensurepip", "--upgrade")
    $pipCheck = Invoke-Quiet -Exe $Py -Arguments @("-m", "pip", "--version")
}
if ($pipCheck.Code -ne 0) {
    Write-Warn "pip indisponible dans .venv — cause probable : ensurepip absent de cette installation Python."
    Write-Warn ("  commande : `"{0}`" -m ensurepip --upgrade" -f $Py)
    Write-Warn "  puis     : .\setup.ps1 -Repair"
    Write-InstallLog "échec : pip absent"
    exit 3
}

if ($WithAsr) {
    Write-Say "option -WithAsr : faster-whisper en plus (ASR non utilisé par Seamless en lecture, ~200 Mo)"
}
Write-Say ("dépendances Python ({0}) — installation (peut prendre 1-2 min)…" -f (Split-Path -Leaf $Req))
Write-InstallLog ("pip install --retries 5 --timeout 60 -r {0}" -f $Req)
$pip = Invoke-PipInstall
Write-InstallLog "--- sortie pip ---"
Write-InstallLog $pip.Output
if (-not [string]::IsNullOrWhiteSpace($pip.Error)) {
    Write-InstallLog "--- pip stderr ---"
    Write-InstallLog $pip.Error
}
if ($pip.Code -ne 0) { Show-PipFailure $pip }

if ($pip.Output -match 'Successfully installed') {
    $line = ($pip.Output -split "`r?`n" | Where-Object { $_ -match '^Successfully installed' } | Select-Object -Last 1)
    if ($line) { Write-Say $line.Trim() }
} else {
    Write-Say "dépendances Python : déjà à jour"
}

$missing = Test-Imports
if ($missing.Count -gt 0) {
    Write-Warn ("vérification post-install : module(s) introuvable(s) : {0}" -f ($missing -join " "))
    Write-Warn ("  commande : `"{0}`" -m pip install -r `"{1}`"" -f $Py, $Req)
    Write-InstallLog ("échec post-check imports : {0}" -f ($missing -join " "))
    exit 6
}

if (-not (Test-SoundDevice)) {
    Write-Warn "sounddevice ne s'importe pas — cause probable : wheel/PortAudio endommagé."
    Write-Warn ("  commande : `"{0}`" -m pip install --force-reinstall sounddevice" -f $Py)
    Write-InstallLog "échec import sounddevice"
    exit 5
}

$missingBins = Get-MissingFfmpeg
if ($missingBins.Count -gt 0 -and $System) {
    if (Get-Command winget -ErrorAction SilentlyContinue) {
        Write-Say ("paquet(s) manquant(s) : {0} — winget install Gyan.FFmpeg" -f ($missingBins -join " "))
        Write-InstallLog "système : winget install Gyan.FFmpeg"
        $old = $ErrorActionPreference
        $ErrorActionPreference = "Continue"
        & winget install --id Gyan.FFmpeg -e --accept-source-agreements --accept-package-agreements 2>&1 |
            ForEach-Object { Write-InstallLog "$_" }
        $wingetCode = $LASTEXITCODE
        $ErrorActionPreference = $old
        Write-InstallLog ("winget exit={0}" -f $wingetCode)
        if ($wingetCode -ne 0) {
            Write-Warn ("winget a renvoyé {0} (déjà installé ou réseau) — vérifiez dans un nouveau terminal" -f $wingetCode)
        } else {
            Write-Warn "ffmpeg installé par winget : rouvrez le terminal (PATH) puis relancez .\setup.ps1"
        }
    } else {
        Write-Warn "winget introuvable — installez ffmpeg : https://www.gyan.dev/ffmpeg/builds/"
    }
    $missingBins = Get-MissingFfmpeg
}
if ($missingBins.Count -gt 0) {
    Write-Warn ("binaire(s) manquant(s) : {0}" -f ($missingBins -join " "))
    Write-Warn "  commande : winget install Gyan.FFmpeg"
    Write-Warn "  puis rouvrez le terminal (PATH) et relancez .\setup.ps1"
    Write-Warn "  (ou : .\setup.ps1 -System)"
    Write-InstallLog ("échec système : {0}" -f ($missingBins -join " "))
    exit 5
}

Write-InstallLog "=== ok ==="
Write-Say ""
if ($WithAsr) {
    Write-Say "ok — ASR installé (optionnel ; non utilisé par Seamless en lecture) — lancez .\lancer.ps1"
} else {
    Write-Say "ok — lancez .\lancer.ps1"
}
exit 0
