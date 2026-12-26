param(
    [ValidateSet("Native", "Tauri")][string]$From = "Native",
    [int]$Port = 8765,
    [int]$DebugPort = 9347,
    [switch]$PrepareOnly,
    [switch]$Prepared,
    [string]$TauriSource
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root
$name = "update-test-from-$($From.ToLower())"
$work = Join-Path $root "target\$name"
$feeds = Join-Path $work "feeds"
$key = Join-Path $work "throwaway.key"
$password = "throwaway"
$installDir = Join-Path $env:LOCALAPPDATA "PalaClips"
$nativeExe = Join-Path $installDir "palaclips.exe"
$tauriExe = Join-Path $installDir "palaclips-app.exe"
$oldExe = if ($From -eq "Tauri") { $tauriExe } else { $nativeExe }
$oldVersion = if ($From -eq "Tauri") { "1.0.0" } else { "2.90.0" }
$newVersion = "2.91.0"
$config = Join-Path $root "target\test-config"
$clip = "Essai\Essai_2026-01-01_12-00-00.mp4"
$replaySeconds = 45
$uninstallKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\PalaClips"
$runKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run"
$startMenu = Join-Path ([Environment]::GetFolderPath("Programs")) "PalaClips.lnk"
$desktop = Join-Path ([Environment]::GetFolderPath("Desktop")) "PalaClips.lnk"
$journalDir = Join-Path $root "target\journals"
New-Item -ItemType Directory -Force $journalDir | Out-Null
$journal = Join-Path $journalDir "$name-$(Get-Date -Format "yyyy-MM-dd_HH-mm").txt"
$failures = [System.Collections.Generic.List[string]]::new()
$texts = (Get-Content (Join-Path $root "crates\app-core\locales\fr.json") -Raw | ConvertFrom-Json).settings

Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes

function Write-Journal([string]$Line) {
    $Line | Tee-Object -FilePath $journal -Append | Write-Host
}

function Assert-That([string]$What, [bool]$Holds) {
    Write-Journal "$(if ($Holds) { 'OK    ' } else { 'ÉCHEC ' }) $What"
    if (-not $Holds) { $failures.Add($What) }
}

function Wait-Until([scriptblock]$Check, [string]$What, [int]$Seconds = 60) {
    $deadline = (Get-Date).AddSeconds($Seconds)
    while ((Get-Date) -lt $deadline) {
        $value = & $Check
        if ($value) { return $value }
        Start-Sleep -Milliseconds 500
    }
    throw "attente dépassée : $What"
}

function Get-InstalledApps {
    Get-Process palaclips, palaclips-app -ErrorAction SilentlyContinue | Where-Object { $_.Path -in @($nativeExe, $tauriExe) }
}

function Stop-Apps {
    Get-InstalledApps | Stop-Process -Force -ErrorAction SilentlyContinue
    Start-Sleep -Seconds 2
}

function Get-DataFingerprint {
    $fingerprint = [ordered]@{}
    $folders = @("$env:APPDATA\com.palawi.palaclips", "$env:LOCALAPPDATA\com.palawi.palaclips", "$env:APPDATA\PalaClips", "$env:LOCALAPPDATA\PalaClips\cache", "$env:LOCALAPPDATA\PalaClips\replay")
    foreach ($dir in $folders) {
        if (-not (Test-Path $dir)) { $fingerprint[$dir] = "absent"; continue }
        foreach ($file in Get-ChildItem $dir -Recurse -File -Force -ErrorAction SilentlyContinue) {
            $fingerprint[$file.FullName] = "$($file.Length) $($file.LastWriteTimeUtc.Ticks)"
        }
    }
    $fingerprint
}

function Get-Entry([string]$Value) {
    (Get-ItemProperty $uninstallKey -ErrorAction SilentlyContinue).$Value
}

function Get-Startup {
    (Get-ItemProperty $runKey -ErrorAction SilentlyContinue).PalaClips
}

function Get-Target([string]$Shortcut) {
    if (Test-Path $Shortcut) { (New-Object -ComObject WScript.Shell).CreateShortcut($Shortcut).TargetPath }
}

function Invoke-Signer([string[]]$Arguments) {
    Push-Location (Join-Path $PSScriptRoot "signer")
    try {
        if (-not (Test-Path "node_modules")) {
            npm ci --ignore-scripts | Out-Null
            if ($LASTEXITCODE -ne 0) { throw "npm ci a échoué dans scripts\signer ($LASTEXITCODE)" }
        }
        npx --no-install tauri signer @Arguments | Out-Null
        if ($LASTEXITCODE -ne 0) { throw "tauri signer $($Arguments[0]) a échoué ($LASTEXITCODE)" }
    }
    finally { Pop-Location }
}

function Assert-TauriSource {
    if (-not $TauriSource) { throw "-TauriSource manquant : le dossier d'une copie du tag v1.5.4 (git worktree add <dossier> v1.5.4)" }
    $needed = [ordered]@{
        "app\src-tauri\tauri.conf.json"   = "ce n'est pas une copie du tag v1.5.4"
        "app\node_modules\.bin\tauri.cmd" = "lance « npm ci » dans son dossier app"
        "third_party\ffmpeg\bin"          = "lance son script scripts\fetch-ffmpeg.ps1"
    }
    foreach ($file in $needed.Keys) {
        if (-not (Test-Path (Join-Path $TauriSource $file))) { throw "$file absent de $TauriSource : $($needed[$file])" }
    }
}

function New-TauriInstaller {
    $config = Join-Path $work "tauri-$oldVersion.json"
    @{
        version = $oldVersion
        bundle  = @{ createUpdaterArtifacts = $false }
        plugins = @{ updater = @{ pubkey = (Get-Content "$key.pub" -Raw).Trim(); dangerousInsecureTransportProtocol = $true } }
    } | ConvertTo-Json -Depth 5 | Set-Content $config -Encoding utf8NoBOM
    $source = (Resolve-Path $TauriSource).Path
    Push-Location (Join-Path $source "app")
    try { npx --no-install tauri build --bundles nsis --config $config 2>&1 | Select-Object -Last 2 | ForEach-Object { Write-Journal "build Tauri $oldVersion : $_" } }
    finally { Pop-Location }
    $built = Join-Path $source "target\release\bundle\nsis\PalaClips_${oldVersion}_x64-setup.exe"
    if ($LASTEXITCODE -ne 0 -or -not (Test-Path $built)) { throw "installeur Tauri $oldVersion non construit" }
    Copy-Item $built $work
}

function New-Clip {
    $file = Join-Path $work $clip
    New-Item -ItemType Directory -Force (Split-Path $file) | Out-Null
    & (Join-Path $root "third_party\ffmpeg\bin\ffmpeg.exe") -hide_banner -loglevel error -y -f lavfi -i "testsrc2=size=640x360:rate=30:duration=2" -c:v h264_mf $file
    if ($LASTEXITCODE -ne 0) { throw "clip d'essai non créé" }
}

function New-Feeds([string]$Installer) {
    New-Item -ItemType Directory -Force $feeds | Out-Null
    Copy-Item $Installer, "$Installer.sig" $feeds
    $served = Join-Path $feeds (Split-Path -Leaf $Installer)
    node (Join-Path $PSScriptRoot "update-manifest.mjs") --installer $served --version $newVersion --base "http://127.0.0.1:$Port/" --notes (Join-Path $work "notes.md") --key "$key.pub" --out (Join-Path $feeds "latest.json") | ForEach-Object { Write-Journal $_ }
    if ($LASTEXITCODE -ne 0) { throw "latest.json non écrit" }
    $feed = Get-Content (Join-Path $feeds "latest.json") -Raw | ConvertFrom-Json
    foreach ($platform in $feed.platforms.PSObject.Properties.Value) {
        $lines = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($platform.signature)) -split "`n"
        $lines[1] = $lines[1].Substring(0, 20) + $(if ($lines[1][20] -eq "A") { "B" } else { "A" }) + $lines[1].Substring(21)
        $platform.signature = [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($lines -join "`n"))
    }
    $feed | ConvertTo-Json -Depth 5 | Set-Content (Join-Path $feeds "latest-bad.json") -Encoding utf8NoBOM
}

function Start-Installed([string]$Exe, [string]$Feed) {
    $env:PALACLIPS_UPDATE_URL = "http://127.0.0.1:$Port/$Feed"
    $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--remote-debugging-port=$DebugPort"
    & (Join-Path $PSScriptRoot "app-isolated.ps1") -MainScreen -Program $Exe -Copy (Join-Path $work $clip) -Settings "{`"language`":`"fr`",`"engine`":{`"replay`":{`"duration_secs`":$replaySeconds}}}"
}

function Find-Element([int]$ProcessId, [string]$Text) {
    $handle = (Get-Process -Id $ProcessId -ErrorAction SilentlyContinue).MainWindowHandle
    if (-not $handle -or $handle -eq [IntPtr]::Zero) { return }
    $window = [System.Windows.Automation.AutomationElement]::FromHandle($handle)
    foreach ($element in $window.FindAll("Descendants", [System.Windows.Automation.Condition]::TrueCondition)) {
        if ($element.Current.Name -like $Text) { return $element }
    }
}

function Invoke-Element([int]$ProcessId, [string]$Text) {
    $action = Wait-Until {
        $element = Find-Element $ProcessId $Text
        if (-not $element -or -not $element.Current.IsEnabled) { return }
        $found = $null
        foreach ($pattern in @([System.Windows.Automation.InvokePattern]::Pattern, [System.Windows.Automation.SelectionItemPattern]::Pattern)) {
            if ($element.TryGetCurrentPattern($pattern, [ref]$found)) { return $found }
        }
    } "« $Text » à l'écran, prêt à être actionné"
    if ($action -is [System.Windows.Automation.InvokePattern]) { $action.Invoke() } else { $action.Select() }
}

# Slint leaves what is scrolled out of the window out of the accessibility tree.
function Expand-Window([int]$ProcessId) {
    $handle = Wait-Until { $shown = (Get-Process -Id $ProcessId -ErrorAction SilentlyContinue).MainWindowHandle; if ($shown -and $shown -ne [IntPtr]::Zero) { $shown } } "fenêtre de l'app"
    $window = [System.Windows.Automation.AutomationElement]::FromHandle($handle)
    $bounds = $window.Current.BoundingRectangle
    $screen = [System.Windows.Automation.AutomationElement]::RootElement.Current.BoundingRectangle
    $window.GetCurrentPattern([System.Windows.Automation.TransformPattern]::Pattern).Resize($bounds.Width, $screen.Height - 160)
}

function Open-UpdateRow([int]$ProcessId) {
    Expand-Window $ProcessId
    Invoke-Element $ProcessId "Réglages"
    Invoke-Element $ProcessId $texts.sections.general
}

function Test-NativeRefusal {
    $app = Start-Installed $nativeExe "latest-bad.json"
    Open-UpdateRow $app.Id
    Invoke-Element $app.Id $texts.general.updateInstall
    Wait-Until { Find-Element $app.Id "*n'est pas celui publié*" } "refus de la signature" | Out-Null
    Assert-That "signature fausse : refusée et dite, l'app tourne encore" (-not $app.HasExited)
    Assert-That "signature fausse : version installée inchangée" ((Get-Entry DisplayVersion) -eq $oldVersion)
    Stop-Apps
}

function Install-FromNative {
    $app = Start-Installed $nativeExe "latest.json"
    Open-UpdateRow $app.Id
    Invoke-Element $app.Id $texts.general.updateInstall
    Wait-Until { $app.HasExited } "app fermée par l'installeur" 180 | Out-Null
}

function Test-TauriRefusal {
    Start-Installed $tauriExe "latest-bad.json" | Out-Null
    node (Join-Path $PSScriptRoot "update-test.mjs") $DebugPort bad $newVersion 2>&1 | ForEach-Object { Write-Journal "signature fausse : $_" }
    Assert-That "signature fausse : refusée par l'app Tauri" ($LASTEXITCODE -eq 0)
    Stop-Apps
}

function Install-FromTauri {
    Start-Installed $tauriExe "latest.json" | Out-Null
    node (Join-Path $PSScriptRoot "update-test.mjs") $DebugPort good $newVersion 2>&1 | ForEach-Object { Write-Journal "bonne signature : $_" }
    if ($LASTEXITCODE -ne 0) { throw "l'app Tauri n'a pas lancé l'installation" }
}

function Test-Installed {
    Wait-Until { (Get-Entry DisplayVersion) -eq $newVersion -and -not (Get-Process "PalaClips*$newVersion*" -ErrorAction SilentlyContinue) } "installeur $newVersion terminé" 180 | Out-Null
    Assert-That "programme natif en $newVersion" ((Get-Item $nativeExe).VersionInfo.ProductVersion -eq $newVersion)
    Assert-That "ancien programme supprimé" (-not (Test-Path $tauriExe))
    Assert-That "MainBinaryName et icône de la liste des applications" ((Get-Entry MainBinaryName) -eq "palaclips.exe" -and (Get-Entry DisplayIcon) -eq "`"$nativeExe`"")
    Assert-That "démarrage avec Windows gardé, vers le nouveau programme" ((Get-Startup) -eq "`"$nativeExe`" --autostart")
    Assert-That "raccourci du menu Démarrer" ((Get-Target $startMenu) -eq $nativeExe)
    Assert-That "raccourci du bureau" ((Get-Target $desktop) -eq $nativeExe)
    $app = Start-Process $nativeExe -PassThru
    Open-UpdateRow $app.Id
    $shown = Wait-Until { Find-Element $app.Id "*Version $newVersion*" } "version $newVersion dans les réglages"
    Assert-That "l'app installée s'ouvre et affiche « $($shown.Current.Name) »" $true
    Stop-Apps
    $kept = Get-Content (Join-Path $config "settings.json") -Raw | ConvertFrom-Json
    Assert-That "réglages gardés : langue et durée du replay" ($kept.language -eq "fr" -and $kept.engine.replay.duration_secs -eq $replaySeconds)
    Assert-That "clip gardé, contenu identique" ((Get-FileHash (Join-Path $work $clip)).Hash -eq (Get-FileHash (Join-Path $config "clips\$clip") -ErrorAction SilentlyContinue).Hash)
}

function New-Trial {
    if ($From -eq "Tauri") { Assert-TauriSource }
    Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue
    New-Item -ItemType Directory -Force $work | Out-Null
    "## Français`n`n- Essai de mise à jour`n`n## English`n`n- Update test" | Set-Content (Join-Path $work "notes.md") -Encoding utf8NoBOM
    Invoke-Signer @("generate", "--ci", "-f", "-p", $password, "-w", $key)
    if (-not (Test-Path "$key.pub")) { throw "clé jetable non créée" }
    $publicKey = (Get-Content "$key.pub" -Raw).Trim()

    $installer = Join-Path $PSScriptRoot "installer.ps1"
    if ($From -eq "Tauri") { New-TauriInstaller } else { & $installer -Version $oldVersion -UpdateKey $publicKey -Output $work | Out-Null }
    $new = & $installer -Version $newVersion -UpdateKey $publicKey -Output $work
    Invoke-Signer @("sign", "-f", $key, "-p", $password, "--app-version", $newVersion, $new)
    if (-not (Test-Path "$new.sig")) { throw "signature d'essai impossible" }
    New-Clip
    New-Feeds $new
}

function Get-Installer([string]$Version) {
    $file = Join-Path $work "PalaClips_${Version}_x64-setup.exe"
    if (-not (Test-Path $file)) { throw "$file introuvable : relance l'essai avec -PrepareOnly" }
    $file
}

$server = $null
$before = $null
$installed = $false
try {
    if (-not $PrepareOnly) {
        if (Get-Process palaclips, palaclips-app -ErrorAction SilentlyContinue) { throw "PalaClips tourne : quitte-le avant l'essai" }
        if ((Test-Path $installDir) -and @(Get-ChildItem $installDir -Force).Count -gt 0 -or (Test-Path $uninstallKey) -or (Get-Startup)) {
            throw "PalaClips est installé ($installDir) : l'essai ne l'écrase pas"
        }
        if ((Test-Path $startMenu) -or (Test-Path $desktop)) { throw "un raccourci PalaClips existe déjà : l'essai ne le remplace pas" }
        $before = Get-DataFingerprint
        Write-Journal "données avant : $($before.Count) entrées (taille et date de chaque fichier)"
    }

    if (-not $Prepared) { New-Trial }
    $old = Get-Installer $oldVersion
    $new = Get-Installer $newVersion
    Write-Journal "prêt : $old puis $new, signés avec une clé jetable"
    if ($PrepareOnly) { return }

    $server = Start-Process node -ArgumentList "`"$(Join-Path $PSScriptRoot "update-feed.mjs")`" $Port `"$feeds`"" -WindowStyle Hidden -PassThru
    $installed = $true
    Start-Process $old -ArgumentList "/S" -Wait
    Assert-That "version $oldVersion installée" ((Get-Entry DisplayVersion) -eq $oldVersion)
    $startup = if ($From -eq "Tauri") { "$tauriExe --autostart" } else { "`"$nativeExe`" --autostart" }
    New-ItemProperty $runKey -Name PalaClips -Value $startup -PropertyType String | Out-Null

    if ($From -eq "Tauri") { Test-TauriRefusal; Install-FromTauri } else { Test-NativeRefusal; Install-FromNative }
    Test-Installed
}
catch {
    Write-Journal "ÉCHEC : $_"
    $failures.Add("$_")
}
finally {
    if ($installed) {
        Stop-Apps
        $uninstaller = Join-Path $installDir "uninstall.exe"
        if (Test-Path $uninstaller) {
            Start-Process $uninstaller -ArgumentList "/S" -Wait
            try { Wait-Until { -not (Test-Path $uninstaller) } "désinstallation" | Out-Null } catch { Write-Journal "$_" }
        }
        Assert-That "désinstallation : dossier supprimé" (-not (Test-Path $installDir))
        Assert-That "désinstallation : clé, démarrage et raccourcis supprimés" (-not ((Test-Path $uninstallKey) -or (Get-Startup) -or (Test-Path $startMenu) -or (Test-Path $desktop)))
    }
    if ($server -and -not $server.HasExited) { Stop-Process -Id $server.Id -Force -ErrorAction SilentlyContinue }
    Remove-Item Env:PALACLIPS_UPDATE_URL, Env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS, Env:PALACLIPS_CONFIG_DIR, Env:PALACLIPS_TEST_WINDOW -ErrorAction SilentlyContinue
    if ($before) {
        $after = Get-DataFingerprint
        $changed = @($before.Keys | Where-Object { $after[$_] -ne $before[$_] }) + @($after.Keys | Where-Object { -not $before.Contains($_) })
        Assert-That "données inchangées$(if ($changed) { " : $($changed -join ' ; ')" })" (-not $changed)
    }
    if ($installed -and -not $failures.Count) {
        Remove-Item $work, $config -Recurse -Force -ErrorAction SilentlyContinue
    }
    elseif ($installed) { Write-Journal "gardés pour chercher la cause : $work et $config" }
    Write-Journal "RÉSULTAT : $(if ($failures.Count) { "ÉCHEC ($($failures.Count))" } elseif ($PrepareOnly) { "essai préparé, rien d'installé" } else { "de $oldVersion à $newVersion, sans écart" })"
}
if ($failures.Count) { exit 1 }
