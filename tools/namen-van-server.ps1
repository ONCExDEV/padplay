# Haalt de namen (titel, artiest, hoesje-id) van alle liedjes op van de muziekserver en zet ze als
# padplay-namen.db naast de lokale database. PadPlay ziet dat vanzelf en vult de namen in.
# Alleen-lezen op de server; daar wordt niets aangepast of achtergelaten.
#
#   powershell -ExecutionPolicy Bypass -File tools\namen-van-server.ps1
#   powershell -ExecutionPolicy Bypass -File tools\namen-van-server.ps1 -Server dev -Data "D:\ergens\.data"

param(
    [string]$Server = "mijnserver",
    [string]$Data = "C:\Users/gebruiker\Downloads\All Projects\server\muziekserver.nl\muziekapp\server\.data"
)

$ErrorActionPreference = "Stop"
$script = Join-Path $PSScriptRoot "namen-van-server.py"
$b64 = Get-Content $script -Raw | ssh -o BatchMode=yes -o ConnectTimeout=10 $Server "python3 -"
if ($LASTEXITCODE -ne 0 -or -not $b64) {
    Write-Error "Ophalen van $Server is niet gelukt (staat de server aan en werkt ssh $Server?)"
}
$bytes = [Convert]::FromBase64String(($b64 -join ""))
$tmp = Join-Path $Data "padplay-namen.db.tmp"
[IO.File]::WriteAllBytes($tmp, $bytes)
Move-Item $tmp (Join-Path $Data "padplay-namen.db") -Force
Write-Host "Klaar: padplay-namen.db bijgewerkt ($([math]::Round($bytes.Length / 1KB)) KB). PadPlay pakt het binnen een paar seconden op."
