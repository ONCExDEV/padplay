# Haalt de hoesjes van de liedjes in je muziekmap op van de muziekserver en zet ze in de map `art`
# naast de lokale database (waar PadPlay ze zoekt). Eén hoesje per liedje (320 px als dat er is);
# hoesjes die er al zijn worden overgeslagen. Alleen-lezen op de server.
# Haal eerst de namen op (namen-van-server.ps1): daarin staat welk hoesje bij welk liedje hoort.
#
#   powershell -ExecutionPolicy Bypass -File tools\hoesjes-van-server.ps1

param(
    [string]$Server = "mijnserver",
    [string]$Data = "C:\Users/gebruiker\Downloads\All Projects\server\muziekserver.nl\muziekapp\server\.data"
)

$ErrorActionPreference = "Stop"
$audio = Join-Path $Data "audio"
$art = Join-Path $Data "art"
New-Item -ItemType Directory -Force $art | Out-Null

# Het serverscript met de lijst liedjes (in de muziekmap) en hoesjes (al aanwezig) erin.
$quote = { param($names) ($names | ForEach-Object { "'" + $_.ToLower().Replace("'", "") + "'" }) -join "," }
$wanted = & $quote (Get-ChildItem $audio -File | ForEach-Object Name)
$have = & $quote (Get-ChildItem $art -File | ForEach-Object Name)
$py = Get-Content (Join-Path $PSScriptRoot "hoesjes-van-server.py") -Raw
$py = $py.Replace("WANTED = set()", "WANTED = {$wanted}").Replace("HAVE = set()", "HAVE = {$($have)}")
if (-not $have) { $py = $py.Replace("HAVE = {}", "HAVE = set()") }
$tmpPy = Join-Path $env:TEMP "padplay-hoesjes.py"
$tmpTar = Join-Path $env:TEMP "padplay-hoesjes.tar"
[IO.File]::WriteAllText($tmpPy, $py)

# Via cmd, zodat de tar byte voor byte binnenkomt (PowerShell 5 maakt van binaire uitvoer tekst).
cmd /c "ssh -o BatchMode=yes -o ConnectTimeout=10 $Server python3 - < `"$tmpPy`" > `"$tmpTar`""
if ($LASTEXITCODE -ne 0) {
    Remove-Item $tmpPy, $tmpTar -ErrorAction SilentlyContinue
    Write-Error "Ophalen van $Server is niet gelukt (staat de server aan en werkt ssh $Server?)"
}
$before = (Get-ChildItem $art -File).Count
tar -xkf $tmpTar -C $art
Remove-Item $tmpPy, $tmpTar
$after = (Get-ChildItem $art -File).Count
# De namendatabase even aanraken: een open PadPlay scant dan opnieuw en laat de hoesjes meteen zien.
$names = Join-Path $Data "padplay-namen.db"
if (Test-Path $names) { (Get-Item $names).LastWriteTime = Get-Date }
Write-Host "Klaar: $($after - $before) hoesjes erbij in $art. PadPlay laat ze binnen een paar seconden zien."
