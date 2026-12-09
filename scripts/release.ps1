# Zet een release van PadPlay klaar in target\dist: padplay.exe en padplay.exe.sha256.
# Publiceert niets: upload die twee bestanden zelf naar een nieuwe release in de publieke repo
# ONCExDEV/padplay-releases, met als tag de versie uit Cargo.toml (bijv. v0.2.0).
#
# Gebruik (vanuit de projectmap, met PadPlay gesloten):
#   powershell -ExecutionPolicy Bypass -File scripts\release.ps1

$ErrorActionPreference = "Stop"
Set-Location (Split-Path $PSScriptRoot -Parent)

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
Write-Host ""
Write-Host "Volgende stap: maak op GitHub in ONCExDEV/padplay-releases een release met tag v$version"
Write-Host "en upload beide bestanden. PadPlay-installaties met een oudere versie zien dan de update."
