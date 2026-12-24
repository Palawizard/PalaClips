[CmdletBinding()]
param(
    [switch]$Force
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$dest = Join-Path $root "third_party/ffmpeg"

if ((Test-Path (Join-Path $dest "bin")) -and -not $Force) {
    Write-Host "FFmpeg déjà présent dans $dest (-Force pour retélécharger)." -ForegroundColor Yellow
    exit 0
}

$release = "autobuild-2026-10-31-12-59"
$asset = "ffmpeg-n8.1.3-27-g8dca1586f4-win64-lgpl-shared-8.1.zip"
$sha256 = "5cef7bc48e513f3cee7c881e8b2999d835541edb1846c3e89443a67f8f8556ab"
$url = "https://github.com/BtbN/FFmpeg-Builds/releases/download/$release/$asset"

$tmp = Join-Path ([System.IO.Path]::GetTempPath()) ("palaclips-ffmpeg-" + [guid]::NewGuid())
New-Item -ItemType Directory -Path $tmp | Out-Null
$zip = Join-Path $tmp $asset

Write-Host "Téléchargement de $url"
Invoke-WebRequest -Uri $url -OutFile $zip -UseBasicParsing
$found = (Get-FileHash $zip -Algorithm SHA256).Hash
if ($found -ne $sha256) {
    Remove-Item -Recurse -Force $tmp
    throw "empreinte inattendue pour $url : $found au lieu de $sha256"
}

Expand-Archive -Path $zip -DestinationPath $tmp -Force
$extracted = Get-ChildItem -Path $tmp -Directory | Select-Object -First 1
if (-not $extracted) { throw "Archive inattendue : aucun dossier dans $asset" }

if (Test-Path $dest) { Remove-Item -Recurse -Force $dest }
New-Item -ItemType Directory -Path (Split-Path -Parent $dest) -Force | Out-Null
Move-Item -Path $extracted.FullName -Destination $dest
Copy-Item -Path (Join-Path $dest "lib/*.lib") -Destination (Join-Path $dest "bin") -Force
Remove-Item -Recurse -Force $tmp

Write-Host "$asset prêt dans $dest" -ForegroundColor Green
