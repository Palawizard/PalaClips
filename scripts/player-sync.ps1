param(
    [int]$Passes = 3,
    [int]$Seconds = 20,
    [switch]$NativeOnly,
    [int]$Port = 9336
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root
$env:PATH = "$root\third_party\ffmpeg\bin;$env:PATH"
$cli = Join-Path $root "target\release\palaclips-cli.exe"
$work = Join-Path $root "target\player-sync"
$journals = Join-Path $root "target\journals"
New-Item -ItemType Directory -Force $work, $journals | Out-Null
$journal = Join-Path $journals ("player-sync-" + (Get-Date -Format "yyyy-MM-dd_HH-mm") + ".txt")
$clip = Join-Path $work "Synchro_flash.mp4"
$mostEarlyMs = 45
$mostLateMs = 125
$fewestPairs = $Seconds - 2
$mostSkipped = 0.01
$captureMs = 1000 / 60
$length = $Seconds + 10
$problems = Join-Path $work "errors.log"

function Write-Journal([string]$Line) { $Line | Tee-Object -FilePath $journal -Append | Write-Host }

trap {
    Write-Journal "échec : $_"
    break
}

function Get-Problem([string]$File) { (Get-Content $File -Tail 3 -ErrorAction SilentlyContinue) -join " " }

function Measure-Offset([string]$File) {
    $result = python -I -X utf8 (Join-Path $root "scripts\measure-av-sync.py") $File --audio 0 --window $length --json 2> $problems | ConvertFrom-Json
    if ($LASTEXITCODE -ne 0 -or (Get-Problem $problems)) { throw "mesure impossible sur $File : $(Get-Problem $problems)" }
    $result
}

function Assert-Offset([string]$Name, [double]$Measured, [double]$Tolerance = 0) {
    foreach ($offset in $Measured, ($Measured - $delay)) {
        if ($offset -lt -$mostEarlyMs - $Tolerance -or $offset -gt $mostLateMs + $Tolerance) { throw ("{0} hors limites : {1:0.0} ms, son de -{2:0} à +{3:0} ms accepté" -f $Name, $offset, ($mostEarlyMs + $Tolerance), ($mostLateMs + $Tolerance)) }
    }
}

function Measure-Playback([string]$Name, [string]$Target, [scriptblock]$Play, [switch]$CheckSound) {
    $means = foreach ($pass in 1..$Passes) {
        $file = Join-Path $work "capture.mp4"
        $log = Join-Path $work "capture.log"
        $options = @("capture-av", "--target", $Target, "--no-mic", "--no-cursor", "--seconds", "$($Seconds + 6)", "--out", $file)
        $capture = Start-Process $cli -ArgumentList $options -NoNewWindow -PassThru -RedirectStandardOutput $log -RedirectStandardError "$log.err"
        $null = $capture.Handle
        Start-Sleep -Seconds 3
        $output = & $Play 2> $problems
        $played = $LASTEXITCODE
        $capture.WaitForExit()
        if ($played -ne 0) { throw "$Name : lecture en échec : $(Get-Problem $problems)" }
        if ($CheckSound) {
            $report = $output | ConvertFrom-Json
            if (-not $report.audible -or $report.sound_losses -gt 0) { throw "$Name : son perdu pendant la lecture" }
            if ($report.outputs_opened -ne 1) { throw "$Name : la sortie audio a changé pendant la lecture" }
            $images = $report.images
            if ($images.skipped -gt $mostSkipped * $images.shown) { throw "$Name : $($images.skipped) images sautées pour $($images.shown) montrées" }
            if ($images.unreadable -gt 0) { throw "$Name : $($images.unreadable) images illisibles" }
            Write-Journal "$Name, passe $pass : décodage par $(if ($images.on_graphics_card) { "la carte graphique" } else { "le processeur" })"
        }
        if ($capture.ExitCode -ne 0) { throw "capture en échec : $(Get-Problem "$log.err")" }
        $result = Measure-Offset $file
        if ($result.pairs -lt $fewestPairs) { throw "$Name : $($result.pairs) paires seulement ($($result.flashes) flashs, $($result.beeps) bips)" }
        $window = $result.windows[0]
        Write-Journal ("{0,-16} passe {1} : {2,3} paires, min {3,6:+0.0;-0.0} ms, moy {4,6:+0.0;-0.0} ms, max {5,6:+0.0;-0.0} ms, dispersion {6:0.0} ms" -f $Name, $pass, $result.pairs, $window.min_ms, $result.mean_ms, $window.max_ms, $result.fit.dispersion_ms)
        if ($CheckSound) {
            Assert-Offset "$Name, passe $pass, moyenne" $result.mean_ms
            Assert-Offset "$Name, passe $pass, minimum" $window.min_ms $captureMs
            Assert-Offset "$Name, passe $pass, maximum" $window.max_ms $captureMs
        }
        Remove-Item $file
        $result.mean_ms
    }
    ($means | Measure-Object -Average).Average
}

cargo build --release -q -p palaclips-cli
if ($LASTEXITCODE -ne 0) { throw "compilation échouée" }
$flash = "color=black:size=2560x1440:rate=60:duration=$length,drawbox=c=white:t=fill:enable='gte(t,0.99)*lt(mod(t+0.001,1),0.05)'"
$beep = "aevalsrc='0.4*sin(2*PI*1000*t)*gte(t,1)*lt(mod(t,1),0.05)':s=48000:c=stereo:d=$length"
ffmpeg -v error -y -f lavfi -i $flash -f lavfi -i $beep -map 0:v -map 1:a -map 1:a -c:v h264_nvenc -b:v 20M -g 120 -pix_fmt yuv420p -c:a aac -b:a 192k `
    -metadata:s:a:0 title="Mix complet" -metadata:s:a:0 handler_name="Mix complet" -metadata:s:a:1 title="Micro" -metadata:s:a:1 handler_name="Micro" $clip 2> $problems
if ($LASTEXITCODE -ne 0) { throw "clip de test non créé : $(Get-Problem $problems)" }
Write-Journal ("clip de test : {0:+0.0;-0.0} ms (positif = son en retard)" -f (Measure-Offset $clip).mean_ms)

$probe = & $cli probe-loopback 2> $problems | ConvertFrom-Json
if ($LASTEXITCODE -ne 0) { throw "retard du loopback non mesuré : $(Get-Problem $problems)" }
$after = $probe.after_output_clock_ms
$delay = $after.mean
Write-Journal ("loopback : {0:+0.0;-0.0} ms après l'horloge de la sortie ({1} signaux, de {2:0.0} à {3:0.0} ms)" -f $delay, $probe.signals, $after.min, $after.max)

function Write-Offset([string]$Name, [double]$Mean) {
    Write-Journal ("{0} : {1:+0.0;-0.0} ms d'après le loopback, {2:+0.0;-0.0} ms d'après l'horloge de la sortie" -f $Name, $Mean, ($Mean - $delay))
}

$native = Measure-Playback "lecteur natif" "primary" { & $cli play $clip --gains "0,1" --seconds $Seconds --fullscreen } -CheckSound
Write-Offset "lecteur natif" $native
if ($NativeOnly) { return }

$already = @(Get-Process palaclips-app -ErrorAction SilentlyContinue).Id
try {
    $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--remote-debugging-port=$Port"
    & (Join-Path $PSScriptRoot "app-isolated.ps1") -MainScreen -Link $clip -Settings '{ "onboarded": true, "engine": { "replay": { "arm_on_startup": false } } }' | Out-Null
    $driver = Join-Path $PSScriptRoot "player-sync.mjs"
    node $driver $Port open 2> $problems
    if ($LASTEXITCODE -ne 0) { throw "lecteur actuel non ouvert : $(Get-Problem $problems)" }
    $current = Measure-Playback "lecteur actuel" "window:palaclips-app.exe" { node $driver $Port play $Seconds }
    Write-Offset "lecteur actuel" $current
}
finally {
    Get-Process palaclips-app -ErrorAction SilentlyContinue | Where-Object { $_.Id -notin $already -and $_.Path -like "$root\target\*" } | Stop-Process -Force -ErrorAction SilentlyContinue
    Remove-Item Env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS, Env:PALACLIPS_CONFIG_DIR, Env:PALACLIPS_TEST_WINDOW -ErrorAction SilentlyContinue
}
Write-Journal "journal : $journal"
