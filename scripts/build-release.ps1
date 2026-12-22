# Construit une archive de release Windows locale, sans signature.
# Refuse un working tree sale sauf avec -AllowDirty.
[CmdletBinding()]
param(
    [switch]$AllowDirty,
    [switch]$SkipTests,
    [string]$OutputDirectory = "target/dist"
)

$ErrorActionPreference = "Stop"

function Invoke-Checked {
    param(
        [string]$Command,
        [string[]]$Arguments
    )
    & $Command @Arguments
    if ($LASTEXITCODE -ne 0) {
        throw "Echec de '$Command $($Arguments -join ' ')' (code $LASTEXITCODE)"
    }
}

$repoRoot = Split-Path -Parent $PSScriptRoot
Set-Location $repoRoot

if (-not $AllowDirty) {
    $status = & git status --porcelain
    if ($LASTEXITCODE -ne 0) {
        throw "git status a echoue"
    }
    if ($status) {
        throw "Working tree sale : committer ou utiliser -AllowDirty."
    }
}

$versionLine = Select-String -Path "Cargo.toml" -Pattern '^version = "([^"]+)"' | Select-Object -First 1
if (-not $versionLine) {
    throw "Version introuvable dans Cargo.toml"
}
$version = $versionLine.Matches[0].Groups[1].Value

if (-not $SkipTests) {
    Invoke-Checked cargo @("fmt", "--all", "--", "--check")
    Invoke-Checked cargo @("clippy", "--locked", "--all-targets", "--features", "audio,ui", "--", "-D", "warnings")
    Invoke-Checked cargo @("test", "--locked", "--all-targets")
}

Invoke-Checked cargo @("build", "--locked", "--release")

$binary = "target/release/seamless.exe"
if (-not (Test-Path $binary)) {
    throw "Binaire absent : $binary (la feature ui est requise)"
}

$arch = switch ($env:PROCESSOR_ARCHITECTURE) {
    "ARM64" { "arm64" }
    "x86" { "x86" }
    default { "x64" }
}

$stage = "target/package/seamless-$version-windows-$arch"
if (Test-Path $stage) {
    Remove-Item -Recurse -Force $stage
}
New-Item -ItemType Directory -Path $stage | Out-Null
New-Item -ItemType Directory -Path $OutputDirectory -Force | Out-Null

Copy-Item -Path $binary -Destination $stage
Copy-Item -Path "README.md" -Destination $stage
Copy-Item -Path "LICENSE" -Destination $stage

$archive = Join-Path $OutputDirectory "seamless-$version-windows-$arch.zip"
Compress-Archive -Path (Join-Path $stage "*") -DestinationPath $archive -Force

$hash = (Get-FileHash -Path $archive -Algorithm SHA256).Hash.ToLowerInvariant()
Write-Output "Archive : $archive"
Write-Output "SHA256  : $hash"
