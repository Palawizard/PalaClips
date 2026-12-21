function Measure-AvSync([string]$File, [int]$Audio = 0, [int]$Window = 60, [switch]$Text, [switch]$Undamaged) {
    $problems = New-TemporaryFile
    try {
        $options = @($File, "--audio", $Audio, "--window", $Window)
        if (-not $Text) { $options += "--json" }
        $output = python -I -X utf8 (Join-Path $PSScriptRoot "measure-av-sync.py") @options 2> $problems
        $code = $LASTEXITCODE
        $cause = (Get-Content $problems -Tail 3) -join " "
        if ($code -ne 0) { throw "mesure impossible sur $File : $cause (code $code)" }
        if ($cause -and $Undamaged) { throw "mesure refusée sur $File, lu avec des erreurs : $cause" }
        if ($cause) {
            $told = "attention, $File lu avec des erreurs : $cause"
            if (Get-Command Write-Journal -ErrorAction SilentlyContinue) { Write-Journal $told } else { Write-Warning $told }
        }
        if ($Text) { $output -join "`n" } else { $output | ConvertFrom-Json }
    } finally {
        Remove-Item $problems -ErrorAction SilentlyContinue
    }
}
