import io, os, sqlite3, sys, tarfile

# Draait op de muziekserver (via hoesjes-van-server.ps1). Stuurt als tar naar stdout: één hoesje per
# liedje waarvan het bestand in WANTED staat (de lokale muziekmap), behalve die er lokaal al zijn (HAVE).
# Alleen-lezen: op de server wordt niets aangepast of achtergelaten.
WANTED = set()  # wordt ingevuld door het ps1-script
HAVE = set()

root = os.path.expanduser('__ROOT__')  # ingevuld door het ps1-script
art = os.path.join(root, 'art')
c = sqlite3.connect('file:' + os.path.join(root, '__DB__') + '?mode=ro', uri=True)
picked = []
for path, artwork in c.execute('select a.path, t.artwork from assets a join tracks t on t.id = a.track_id'):
    name = path.split('?')[0].replace('\\', '/').rsplit('/', 1)[-1].lower()
    i = (artwork or '').split('?')[0].rsplit('/', 1)[-1]
    if not i or (WANTED and name not in WANTED):
        continue
    if any(i + s in HAVE for s in ('-320.jpg', '-src.jpg', '-128.jpg', '.jpg')):
        continue
    for s in ('-320.jpg', '-src.jpg', '-128.jpg', '.jpg'):
        f = os.path.join(art, i + s)
        if os.path.isfile(f):
            picked.append(i + s)
            break
picked = sorted(set(picked))
out = tarfile.open(fileobj=sys.stdout.buffer, mode='w|')
size = 0
for n in picked:
    out.add(os.path.join(art, n), arcname=n)
    size += os.path.getsize(os.path.join(art, n))
out.close()
sys.stderr.write('%d hoesjes, %.1f MB\n' % (len(picked), size / 1e6))
