import base64, os, sqlite3, sys, tempfile

# Draait op de muziekserver (via namen-van-server.ps1). Leest de database alleen (mode=ro) en neemt
# alleen de namen mee (tracks + assets): geen accounts, sessies of afspeellijsten.
root = os.path.expanduser('__ROOT__')  # ingevuld door het ps1-script
src = sqlite3.connect('file:' + os.path.join(root, '__DB__') + '?mode=ro', uri=True)
fd, tmp = tempfile.mkstemp(suffix='.db')
os.close(fd)
dst = sqlite3.connect(tmp)
dst.execute('create table tracks (id text primary key, title text not null, artist text not null, artwork text)')
dst.execute('create table assets (track_id text primary key, path text not null)')
dst.executemany('insert into tracks values (?,?,?,?)', src.execute('select id, title, artist, artwork from tracks'))
dst.executemany('insert or replace into assets values (?,?)', src.execute('select track_id, path from assets'))
dst.commit()
counts = (dst.execute('select count(*) from tracks').fetchone()[0], dst.execute('select count(*) from assets').fetchone()[0])
dst.close()
data = open(tmp, 'rb').read()
os.remove(tmp)
sys.stderr.write('%d liedjes, %d bestanden\n' % counts)
sys.stdout.write(base64.b64encode(data).decode())
