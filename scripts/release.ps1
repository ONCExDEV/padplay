# Zet een release van PadPlay klaar in target\dist: padplay.exe en padplay.exe.sha256.
# Met -Publish wordt die ook als GitHub-release in ONCExDEV/padplay gezet (tag = versie uit
# Cargo.toml, bijv. v0.2.0). Daarvoor moet de GitHub CLI (gh) ingelogd zijn en moet de commit van
# deze versie al gepusht zijn. Zonder -Publish wordt niets gepubliceerd.
#
# Gebruik (vanuit de projectmap, met PadPlay gesloten):
#   powershell -ExecutionPolicy Bypass -File scripts\release.ps1
#   powershell -ExecutionPolicy Bypass -File scripts\release.ps1 -Publish

param([switch]$Publish)

$ErrorActionPreference = "Stop"
Set-Location (Split-Path $PSScriptRoot -Parent)
$repo = "ONCExDEV/padplay"

$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
Write-Host "PadPlay $version bouwen..."
cargo build --release --locked --offline
if ($LASTEXITCODE -ne 0) { throw "bouwen mislukt" }

$dist = "target\dist"
New-Item -ItemType Directory -Force $dist | Out-Null
Copy-Item target\release\padplay.exe "$dist\padplay.exe" -Force
$hash = (Get-FileHash "$dist\padplay.exe" -Algorithm SHA256).Hash.ToLowerInvariant()
[IO.File]::WriteAllText((Resolve-Path $dist).Path + "\padplay.exe.sha256", "$hash  padplay.exe`n", (New-Object Text.UTF8Encoding $false))

Write-Host ""
Write-Host "Klaar in $dist :"
Write-Host "  padplay.exe         $((Get-Item "$dist\padplay.exe").Length) bytes"
Write-Host "  padplay.exe.sha256  $hash"

if (-not $Publish) {
    Write-Host ""
    Write-Host "Niet gepubliceerd. Gebruik -Publish om release v$version in $repo te maken."
    return
}

$gh = (Get-Command gh -ErrorAction SilentlyContinue).Source
if (-not $gh) { $gh = "$env:ProgramFiles\GitHub CLI\gh.exe" }
if (-not (Test-Path $gh)) { throw "GitHub CLI (gh) niet gevonden" }
# Foutuitvoer van gh ("release not found") mag het script hier niet stoppen.
$ErrorActionPreference = "Continue"
& $gh release view "v$version" --repo $repo 2>&1 | Out-Null
$exists = $LASTEXITCODE -eq 0
$ErrorActionPreference = "Stop"
if ($exists) { throw "release v$version bestaat al; verhoog eerst de versie in Cargo.toml" }
& $gh release create "v$version" "$dist\padplay.exe" "$dist\padplay.exe.sha256" --repo $repo --title "PadPlay $version" --notes "PadPlay $version. Bestaande installaties werken zichzelf bij via Bijwerken en herstarten."
if ($LASTEXITCODE -ne 0) { throw "release maken mislukt" }
Write-Host "Release v$version staat in $repo. PadPlay-installaties met een oudere versie zien de update."
