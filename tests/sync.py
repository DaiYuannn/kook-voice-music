"""Run after building frontend/dist. Starts a loopback server with audio and KOOK disconnected."""
import tempfile, shutil, os, subprocess, pathlib, json, time, socket, concurrent.futures, urllib.request, urllib.error, sqlite3
from playwright.sync_api import sync_playwright, expect

root=pathlib.Path(__file__).resolve().parents[1]
tmp=tempfile.TemporaryDirectory()
work=pathlib.Path(tmp.name)
with socket.socket() as sock:
    sock.bind(('127.0.0.1',0))
    port=sock.getsockname()[1]
site=f'http://127.0.0.1:{port}'
def call(path='state',data=None,rev=None):
    req=urllib.request.Request(site+'/api/v1/'+path, json.dumps(data).encode() if data is not None else None,headers={'Content-Type':'application/json'})
    if rev is not None:req.add_header('X-Player-Revision',str(rev))
    if path in ('player/volume','player/seek'):req.method='PUT'
    try:
        with urllib.request.urlopen(req,timeout=3) as r:return json.load(r)
    except urllib.error.HTTPError as e:return e.code
def build():
    shutil.copytree(root/'backend',work/'backend',ignore=shutil.ignore_patterns('target'))
    manifest=work/'backend/Cargo.toml'
    manifest.write_text(manifest.read_text().replace('name = "kook-music"', 'name = "sync-fixture"'))
    p=work/'backend/src/main.rs'
    s=p.read_text()
    s=s[:s.index('    kook::spawn_gateway')]+s[s.index('    let port = cfg.port;'):]
    s=s[:s.index('    for extra in')]+s[s.index('    // 每个 listener'):]
    p.write_text(s)
    env=dict(os.environ,CARGO_TARGET_DIR=str(root/'backend/target'))
    subprocess.run(['cargo','build','--offline','--target-dir',str(root/'backend/target'),'--profile','dev','--bin','sync-fixture'],cwd=work/'backend',env=env,check=True)
    shutil.copy(root/'backend/target/debug/sync-fixture',work/'server')
    shutil.copytree(root/'desktop',work/'desk')
    p=work/'desk/main.go'
    p.write_text(p.read_text().replace('var defaultSite = ""', f'var defaultSite = "{site}"'))
    subprocess.run(['go','build','-o',str(work/'remote'),'.'],cwd=work/'desk',check=True)
def start():
    env={k:v for k,v in os.environ.items() if not k.startswith('KOOK_')}
    env.update(KOOK_MUSIC_PORT=str(port),KOOK_MUSIC_DB=str(work/'test.sqlite'),KOOK_MUSIC_WEB_ROOT=str(root/'frontend/dist'))
    server=subprocess.Popen([str(work/'server')],env=env)
    for _ in range(100):
        try:call();return server
        except OSError:time.sleep(.05)
    server.terminate()
    raise RuntimeError('server unavailable')
def run():
    global server
    with sync_playwright() as pw:
        browser=pw.chromium.launch(executable_path=os.getenv('CHROMIUM'))
        pages=[]
        errors=[]
        for _ in range(3):
            proc=subprocess.Popen([str(work/'remote'),'test'],stdout=subprocess.PIPE)
            clients.append(proc)
            page=browser.new_page(viewport={'width':390,'height':640})
            page.set_default_timeout(5000)
            page.on('pageerror',lambda e:errors.append(str(e)))
            pages.append(page)
            page.goto(proc.stdout.readline().decode().strip())
            expect(page.locator('#status')).to_contain_text('实时同步',timeout=6000)
        a,b,c=pages
        web=browser.new_page()
        web.goto(site)
        expect(web.get_by_text('实时连接')).to_be_visible()
        print('3 desktop processes + web connected',flush=True)
        def add(i):
            return call('queue',dict(source='qq_music',source_id=str(i),title='歌曲'+str(i),artist='模拟歌手',duration_ms=270000))
        with concurrent.futures.ThreadPoolExecutor(6) as pool:
            list(pool.map(add,range(1,7)))
            s=call()
            assert len({x['id'] for x in s['queue']})==6
            for page in pages:expect(page.locator('.row')).to_have_count(6)
            a.click('#play')
            expect(b.locator('#src')).to_contain_text('播放中')
            s=call()
            expect(web.get_by_text(s['current']['title'],exact=True).first).to_be_visible()
            b.click('#play')
            expect(c.locator('#src')).to_contain_text('已暂停')
            c.click('#seek')
            expect(a.locator('#pos')).to_have_text('2:15')
            b.click('#mute')
            expect(c.locator('#level')).to_have_text('0%')
            s=call()
            replies=list(pool.map(lambda i:call('player/skip',{},s['revision']),range(3)))
            assert replies.count(409)==2 and call()['current']['id']==s['queue'][0]['id']
            assert call('player/seek',{'position_ms':111},s['revision'])==409
            print('6 adds, pause, seek, mute and concurrent skip PASS',flush=True)
            for page in pages:expect(page.locator('#title')).to_have_text(s['queue'][0]['title'])
            a.bring_to_front()
            a.click('#mini')
            a.wait_for_function("!!documentPictureInPicture.window?.document.querySelector('.compact')")
            b.click('#skip')
            expect(c.locator('#title')).to_have_text(s['queue'][1]['title'])
            a.wait_for_function("title=>documentPictureInPicture.window.document.querySelector('#title').textContent===title",arg=s['queue'][1]['title'])
            a.evaluate('documentPictureInPicture.window.close()')
            expect(a.locator('#mini')).to_be_visible()
            print('mini mode received pushed skip',flush=True)
            before=call()
            server.terminate();server.wait()
            expect(b.locator('#status')).to_contain_text('重连')
            server=start()
            saved=call()
            assert saved['revision']==before['revision'] and saved['current']['id']==before['current']['id']
            for page in pages:expect(page.locator('#status')).to_contain_text('实时同步',timeout=15000)
            expect(web.get_by_text('实时连接')).to_be_visible(timeout=12000)
            call('player/volume',{'value':44})
            for page in pages:expect(page.locator('#level')).to_have_text('44%')
            expect(web.get_by_text('44%',exact=True)).to_be_visible()
            before=call()
            call('player/stop',{},before['revision'])
            call('queue',dict(autoplay=True,source='qq_music',source_id='sample',title='测试'))
            after=call()
            assert after['current']['id']==before['current']['id'] and after['revision']==before['revision']+2
            assert not errors,errors
            print('restart, persisted state and four clients reconnected PASS',flush=True)
        browser.close()

if __name__=='__main__':
    clients=[]
    build()
    server=start()
    try:run()
    finally:
        for proc in clients+[server]:proc.terminate();proc.wait()
