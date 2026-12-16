"""Run with directory containing the isolated sync-fixture as server, desktop and frontend/dist."""
import sync as t
from pathlib import Path
import sys
t.root=Path(sys.argv[1]).resolve()
t.shutil.copy(t.root/'server',t.work/'server')
t.shutil.copytree(t.root/'desktop',t.work/'desk')
p=t.work/'desk/main.go'
p.write_text(p.read_text().replace('var defaultSite = ""', f'var defaultSite = "{t.site}"'))
t.subprocess.run(['go','build','-o',str(t.work/'remote'),'.'],cwd=p.parent,check=True)
server=t.start()
clients=[]
counts=dict(state=0,history=0)
def monitor(r):
    key=r.url.split('?')[0].split('/')[-1]
    if key in counts:counts[key]+=1
try:
    db=t.sqlite3.connect(t.work/'test.sqlite')
    db.execute('CREATE TABLE writes(op TEXT)')
    for op in ['insert','delete','update']:
        db.execute(f"CREATE TRIGGER log_{op} AFTER {op} ON queue_items BEGIN INSERT INTO writes VALUES ('{op}'); END")
    db.commit()
    def rows():return db.execute("select count(*) from writes").fetchone()[0]
    for i in range(30):
        assert isinstance(t.call('queue',dict(source='qq_music',source_id=str(i),title='Track '+str(i))),dict)
    result={'append_30_queue_rows':rows()}
    with t.sync_playwright() as w:
        b=w.chromium.launch(executable_path=t.os.getenv('CHROMIUM'))
        pages=[]
        for _ in range(3):
            proc=t.subprocess.Popen([str(t.work/'remote'),'test'],stdout=t.subprocess.PIPE)
            clients.append(proc)
            a=b.new_page()
            a.on('request',monitor)
            a.goto(proc.stdout.readline().decode().strip())
            t.expect(a.locator('#status')).to_contain_text('实时同步')
            pages.append(a)
        web=b.new_page()
        web.on('request',monitor)
        web.goto(t.site)
        t.expect(web.get_by_text('实时连接')).to_be_visible()
        web.wait_for_timeout(1000)
        for k in counts:counts[k]=0
        web.wait_for_timeout(11500)
        result['idle_11_5s']=counts.copy()
        for k in counts:counts[k]=0
        for i in range(10):
            assert t.call('player/volume',{'value':30+i})['volume']==30+i
            web.wait_for_timeout(400)
        for page in pages:t.expect(page.locator('#level')).to_have_text('39%')
        t.expect(web.get_by_text('39%',exact=True)).to_be_visible()
        result['volume_10_queue_rows']=rows()-result['append_30_queue_rows']
        result['volume_10_http']=counts.copy()
        print(t.json.dumps(result))
        b.close()
finally:
    for p in clients+[server]:p.terminate();p.wait()
