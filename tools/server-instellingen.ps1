# Vult ontbrekende serverinstellingen aan uit tools\server.local.ps1 (wordt gedot-sourced door de
# server-scripts; parameters op de opdrachtregel gaan voor).
$given = @{ Server = $Server; Data = $Data; RemoteRoot = $RemoteRoot; RemoteDb = $RemoteDb }
$local = Join-Path $PSScriptRoot "server.local.ps1"
if (Test-Path $local) { . $local }
foreach ($k in @($given.Keys)) {
    if ($given[$k]) { Set-Variable -Name $k -Value $given[$k] }
}
foreach ($k in "Server", "Data", "RemoteRoot", "RemoteDb") {
    if (-not (Get-Variable -Name $k -ValueOnly -ErrorAction SilentlyContinue)) {
        throw "Instelling '$k' ontbreekt: geef -$k mee of zet hem in tools\server.local.ps1 (zie tools\server.example.ps1)"
    }
}
