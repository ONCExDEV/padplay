# Voorbeeld voor de server-scripts. Kopieer naar tools\server.local.ps1 (staat in .gitignore) en
# vul je eigen waarden in. Parameters op de opdrachtregel gaan voor.
$Server = "mijnserver"                 # SSH-naam van de muziekserver (uit ~/.ssh/config)
$Data = "D:\pad\naar\server\.data"     # lokale map met de database en de muziek
$RemoteRoot = "~/muziekserver/.data"   # map met de database op de server
$RemoteDb = "muziek.db"                # databasebestand op de server
