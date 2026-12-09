# Haalt de namen (titel, artiest, hoesje-id) van alle liedjes op van de muziekserver en zet ze als
# padplay-namen.db naast de lokale database. PadPlay ziet dat vanzelf en vult de namen in.
# Alleen-lezen op de server; daar wordt niets aangepast of achtergelaten.
#
# Instellingen in tools\server.local.ps1 (zie tools\server.example.ps1) of als parameters.
#
#   powershell -ExecutionPolicy Bypass -File tools\namen-van-server.ps1
#   powershell -ExecutionPolicy Bypass -File tools\namen-van-server.ps1 -Server mijnserver -Data "D:\ergens\.data"

param([string]$Server, [string]$Data, [string]$RemoteRoot, [string]$RemoteDb)

$ErrorActionPreference = "Stop"
. (Join-Path $PSScriptRoot "server-instellingen.ps1")
$py = (Get-Content (Join-Path $PSScriptRoot "namen-van-server.py") -Raw).Replace("__ROOT__", $RemoteRoot).Replace("__DB__", $RemoteDb)
$b64 = $py | ssh -o BatchMode=yes -o ConnectTimeout=10 $Server "python3 -"
if ($LASTEXITCODE -ne 0 -or -not $b64) {
    Write-Error "Ophalen van $Server is niet gelukt (staat de server aan en werkt ssh $Server?)"
}
$bytes = [Convert]::FromBase64String(($b64 -join ""))
$tmp = Join-Path $Data "padplay-namen.db.tmp"
[IO.File]::WriteAllBytes($tmp, $bytes)
Move-Item $tmp (Join-Path $Data "padplay-namen.db") -Force
Write-Host "Klaar: padplay-namen.db bijgewerkt ($([math]::Round($bytes.Length / 1KB)) KB). PadPlay pakt het binnen een paar seconden op."
