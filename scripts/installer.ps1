param(
    [string]$Version,
    [string]$Output,
    [string]$UpdateKey,
    [switch]$NoBuild,
    [switch]$CheckOnly
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$tools = Join-Path $root "target\tools\nsis-3.13"
if (-not $Output) { $Output = Join-Path $root "target\installer" }

$nsis = @{
    Url    = "https://github.com/tauri-apps/binary-releases/releases/download/nsis-3.13/nsis-3.13.zip"
    Sha256 = "ba63dffc4410ee89193e1cb5a41989991bd77c61068da17e3156d136b7b0b3d8"
}
$plugin = @{
    Url    = "https://github.com/tauri-apps/nsis-tauri-utils/releases/download/nsis_tauri_utils-v0.5.3/nsis_tauri_utils.dll"
    Sha256 = "5ba143b5db4a87d32d6e7802e033330aae56cbceabe0d1e3ba41948385ad4709"
}

function Get-Pinned([hashtable]$File, [string]$Path) {
    if (-not (Test-Path $Path)) {
        Write-Host "Téléchargement de $($File.Url)"
        Invoke-WebRequest -Uri $File.Url -OutFile $Path -UseBasicParsing
    }
    $found = (Get-FileHash $Path -Algorithm SHA256).Hash
    if ($found -ne $File.Sha256) {
        Remove-Item $Path -Force
        throw "empreinte inattendue pour $($File.Url) : $found au lieu de $($File.Sha256)"
    }
}

function Get-Nsis {
    $plugins = Join-Path $tools "plugins"
    New-Item -ItemType Directory -Force $plugins | Out-Null
    $archive = Join-Path $tools "nsis-3.13.zip"
    Get-Pinned $nsis $archive
    Get-Pinned $plugin (Join-Path $plugins "nsis_tauri_utils.dll")
    Expand-Archive -Path $archive -DestinationPath $tools -Force
    @{ Compiler = Join-Path $tools "nsis-3.13\Bin\makensis.exe"; Plugins = $plugins }
}

if (-not $Version) {
    $manifest = Get-Content (Join-Path $root "Cargo.toml") -Raw
    if ($manifest -notmatch '(?ms)^\[workspace\.package\].*?^version = "([^"]+)"') { throw "version introuvable dans Cargo.toml" }
    $Version = $Matches[1]
}
if ($Version -notmatch '^\d+\.\d+\.\d+$') { throw "version invalide : $Version" }

$binary = Join-Path $root $(if ($CheckOnly) { "LICENSE" } else { "target\release\palaclips.exe" })
if (-not ($NoBuild -or $CheckOnly)) {
    $env:PALACLIPS_BUILD_VERSION = $Version
    $env:PALACLIPS_BUILD_UPDATE_KEY = $UpdateKey
    try {
        cargo build --release --locked --manifest-path (Join-Path $root "Cargo.toml") -p palaclips
        if ($LASTEXITCODE -ne 0) { throw "compilation impossible" }
    }
    finally {
        Remove-Item Env:PALACLIPS_BUILD_VERSION, Env:PALACLIPS_BUILD_UPDATE_KEY -ErrorAction SilentlyContinue
    }
}
if (-not (Test-Path $binary)) { throw "$binary introuvable" }
$built = (Get-Item $binary).VersionInfo.ProductVersion
if (-not $CheckOnly -and $built -ne $Version) { throw "$binary est en version $built, pas $Version" }
if ([Text.Encoding]::Latin1.GetString([IO.File]::ReadAllBytes($binary)) -match "VCRUNTIME140") { throw "$binary a besoin de vcruntime140.dll, absent d'un Windows neuf" }

$script = Join-Path $root "crates\app\installer\palaclips.nsi"
$fallback = (Select-String -Path $script -Pattern '^!insertmacro MUI_LANGUAGE "(\w+)"' | Select-Object -First 1).Matches.Groups[1].Value
if ($fallback -ne "English") { throw "la première langue de l'installeur sert à tout autre Windows : English attendu, pas $fallback" }

$tool = Get-Nsis
New-Item -ItemType Directory -Force $Output | Out-Null
$installer = Join-Path (Resolve-Path $Output).Path $(if ($CheckOnly) { "check.exe" } else { "PalaClips_${Version}_x64-setup.exe" })
Remove-Item Env:NSISDIR -ErrorAction SilentlyContinue
& $tool.Compiler /V2 /WX /NOCONFIG /INPUTCHARSET UTF8 "/DVERSION=$Version" "/DBINARY=$binary" "/DPLUGINS=$($tool.Plugins)" "/DOUTFILE=$installer" $script | Out-Host
if ($LASTEXITCODE -ne 0) { throw "makensis a échoué ($LASTEXITCODE)" }
if ($CheckOnly) { Remove-Item $installer; return }

$installer
