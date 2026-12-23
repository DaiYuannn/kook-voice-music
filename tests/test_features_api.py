import json, urllib.request, urllib.error, base64, time, sys

BASE = 'https://music.shupukeji.site'
def req(method, path, body=None, headers=None, opener=None):
    h = {'User-Agent': 'kook-music-test'}
    if headers: h.update(headers)
    data = None
    if body is not None:
        data = json.dumps(body).encode()
        h['Content-Type'] = 'application/json'
    r = urllib.request.Request(BASE + path, data=data, method=method, headers=h)
    try:
        with urllib.request.urlopen(r, timeout=60) as resp:
            raw = resp.read()
            ct = resp.headers.get('Content-Type', '')
            if raw and 'json' in ct:
                return resp.status, json.loads(raw.decode()), resp.headers
            return resp.status, raw, resp.headers
    except urllib.error.HTTPError as e:
        raw = e.read()
        try: val = json.loads(raw.decode())
        except Exception: val = raw[:200]
        return e.code, val, e.headers

def expect(c, msg):
    if not c:
        raise AssertionError(msg)

# health / state
code, st, _ = req('GET', '/api/v1/state')
print('state', code, 'queue', len(st.get('queue', [])), 'rev', st.get('revision'))
if code == 401:
    print('NEED ACCESS TOKEN'); sys.exit(2)

# pwa assets
for p in ['/manifest.webmanifest', '/sw.js', '/icons/icon-192.png', '/']:
    c, b, _ = req('GET', p)
    expect(c == 200, f'pwa {p} -> {c}')
print('pwa assets ok')

# queue batch / dedupe / patch
batch = {
    'items': [
        {'source': 'netease', 'source_id': 'test_dedupe_1', 'title': '测试歌曲一', 'artist': '测试', 'duration_ms': 1000},
        {'source': 'netease', 'source_id': 'test_dedupe_2', 'title': '测试歌曲二', 'artist': '测试', 'duration_ms': 1000},
        {'source': 'netease', 'source_id': 'test_dedupe_1', 'title': '测试歌曲一', 'artist': '测试', 'duration_ms': 1000},
    ],
    'mode': 'append', 'autoplay': False, 'requested_by': 'api_test',
}
c, snap, _ = req('POST', '/api/v1/queue/batch', batch)
expect(c == 200, f'batch {c} {snap}')
q = snap.get('queue', [])
print('batch queue', [(x['source_id'], x.get('count')) for x in q])
a = [x for x in q if x['source_id'] == 'test_dedupe_1']
expect(len(a) == 1 and a[0]['count'] == 2, 'dedupe/count failed')
# add single next via queue add autoplay false mode next
c, snap, _ = req('POST', '/api/v1/queue', {
    'source': 'netease', 'source_id': 'test_next_3', 'title': '插队歌', 'artist': '测试',
    'mode': 'next', 'autoplay': False, 'requested_by': 'api_test',
})
expect(c == 200 and snap['queue'][0]['source_id'] == 'test_next_3', 'next insert failed')
qid = snap['queue'][1]['id']
rev = snap['revision']
c, snap2, _ = req('PATCH', f'/api/v1/queue/{qid}', {'action': 'top'}, headers={'X-Player-Revision': str(rev)})
expect(c == 200 and snap2['queue'][0]['id'] == qid, f'queue top failed {c} {snap2}')
print('queue ops ok')

# clear queue
c, snap, _ = req('DELETE', '/api/v1/queue')
expect(c == 200 and len(snap['queue']) == 0, 'queue clear failed')

# favorites
fav = {'source': 'netease', 'source_id': 'test_fav_1', 'title': '收藏测试', 'artist': '测试', 'duration_ms': 1234, 'requested_by': 'api_test'}
c, f, _ = req('POST', '/api/v1/favorites', fav)
expect(c == 200 and f.get('id'), f'fav add {c} {f}')
fid = f['id']
c, fl, _ = req('GET', '/api/v1/favorites')
expect(c == 200 and any(x['id'] == fid for x in fl['items']), 'fav list')
c, _, _ = req('DELETE', f'/api/v1/favorites/{fid}')
expect(c == 200, 'fav delete')
print('favorites ok')

# playlists
c, pl, _ = req('POST', '/api/v1/playlists', {'name': 'API测试歌单', 'requested_by': 'api_test'})
expect(c == 200 and pl.get('id'), f'playlist create {c} {pl}')
pid = pl['id']
items = [
    {'source': 'netease', 'source_id': 'test_fav_1', 'title': '收藏测试', 'artist': '测试'},
    {'source': 'netease', 'source_id': 'test_dedupe_2', 'title': '测试歌曲二', 'artist': '测试'},
]
c, r, _ = req('POST', f'/api/v1/playlists/{pid}/items', {'items': items})
expect(c == 200 and r['added'] == 2, f'playlist add {c} {r}')
c, r2, _ = req('POST', f'/api/v1/playlists/{pid}/items', {'items': items})
expect(c == 200 and r2['added'] == 0, 'playlist dedupe failed')
c, pls, _ = req('GET', '/api/v1/playlists')
expect(c == 200 and any(x['id'] == pid and x['item_count'] == 2 for x in pls['items']), 'playlist list')
c, pdet, _ = req('GET', f'/api/v1/playlists/{pid}/items')
expect(c == 200 and len(pdet['items']) == 2 and pdet['name'] == 'API测试歌单', 'playlist detail')
ids = [x['id'] for x in pdet['items']]
c, _, _ = req('PATCH', f'/api/v1/playlists/{pid}/reorder', {'ids': ids[::-1]})
expect(c == 200, 'playlist reorder')
c, _, _ = req('PATCH', f'/api/v1/playlists/{pid}', {'name': '改名测试'})
expect(c == 200, 'playlist rename')
c, _, _ = req('DELETE', f'/api/v1/playlists/{pid}/items/{ids[0]}')
expect(c == 200, 'playlist item delete')
c, _, _ = req('DELETE', f'/api/v1/playlists/{pid}')
expect(c == 200, 'playlist delete')
print('playlists ok')

# history list has id
c, hist, _ = req('GET', '/api/v1/history?limit=5')
expect(c == 200 and 'items' in hist, 'history')
if hist['items']:
    expect('id' in hist['items'][0], 'history id missing')
print('history ok', len(hist['items']))

# lyrics
c, ly, _ = req('GET', '/api/v1/lyrics?source=netease&source_id=211277')
print('lyrics netease', c, 'supported', ly.get('supported'), 'lines', len(ly.get('lines') or []), 'msg', ly.get('message'))
expect(c == 200 and ly.get('supported'), 'lyrics netease failed')
c, ly2, _ = req('GET', '/api/v1/lyrics?source=netease&source_id=211277')
expect(c == 200 and len(ly2.get('lines') or []) == len(ly.get('lines') or []), 'lyrics cache')
c, lyq, _ = req('GET', '/api/v1/lyrics?source=qq_music&source_id=002sFa2u0fZe0d')
print('lyrics qq', c, 'supported', lyq.get('supported'), 'lines', len(lyq.get('lines') or []), 'msg', lyq.get('message'))

# audio settings
c, au, _ = req('GET', '/api/v1/player/audio')
expect(c == 200 and 'settings' in au and len(au.get('presets', [])) >= 7 and len(au.get('bands', [])) == 10, f'audio get {c}')
orig = au['settings']
c, au2, _ = req('PUT', '/api/v1/player/audio', {'eq_preset': 'bass', 'normalize': False, 'target_lufs': -14})
expect(c == 200 and au2['settings']['eq_preset'] == 'bass' and au2['settings']['normalize'] is False, f'audio put {c} {au2}')
expect(max(au2['settings']['eq_gains']) > 4, 'preset gains not applied')
c, au3, _ = req('PUT', '/api/v1/player/audio', {'eq_preset': 'flat', 'normalize': True, 'target_lufs': -16, 'bass_boost': 0})
expect(c == 200 and au3['settings']['eq_preset'] == 'flat' and all(abs(x) < 0.01 for x in au3['settings']['eq_gains']), 'audio restore')
print('audio ok')

# stats
c, sp, _ = req('GET', '/api/v1/stats/plays?range=7d&limit=5&user=api_test')
expect(c == 200 and 'top_tracks' in sp and 'top_requesters' in sp, f'stats {c} {sp}')
print('stats ok', sp.get('total_plays'), 'me', bool(sp.get('me')))

# invite + redeem
c, inv, _ = req('POST', '/api/v1/invite', {'ttl_hours': 1})
expect(c == 200 and inv.get('url') and inv.get('qr_png_base64'), f'invite {c} {inv}')
png = base64.b64decode(inv['qr_png_base64'])
expect(png[:8] == bytes([137,80,78,71,13,10,26,10]), 'qr png invalid')
c, red, hdrs = req('POST', '/api/v1/invite/redeem', {'token': inv['token']})
expect(c == 200 and red.get('ok'), f'redeem {c} {red}')
sc = hdrs.get('Set-Cookie', '')
print('invite ok url_len', len(inv['url']), 'png', len(png), 'set-cookie', bool(sc))
c, bad, _ = req('POST', '/api/v1/invite/redeem', {'token': 'not-a-real-token'})
expect(c == 400, f'bad invite should fail {c}')
print('ALL API TESTS PASSED')
