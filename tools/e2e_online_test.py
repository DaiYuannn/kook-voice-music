import json, urllib.request, time, sys

base = "http://127.0.0.1:8787/api/v1"


def call(method, path, body=None):
    data = json.dumps(body).encode() if body is not None else None
    req = urllib.request.Request(base + path, data=data, method=method, headers={"Content-Type": "application/json"})
    try:
        r = urllib.request.urlopen(req, timeout=45)
        return r.status, json.loads(r.read() or b"{}")
    except urllib.error.HTTPError as e:
        return e.code, json.loads(e.read() or b"{}")


def get(p):
    return json.loads(urllib.request.urlopen(base + p, timeout=10).read())


# 1) 统一搜索
code, s = call("GET", "/search?q=" + urllib.request.quote("纯音乐"))
items = s.get("items", [])
print("search netease+qq: code=%s n=%d warnings=%s" % (code, len(items), s.get("warnings")))
for it in items[:6]:
    print("  %-10s %-22s %s | %s" % (it["source"], it["source_id"], it["title"][:24], it["artist"]))

# 2) 网易云点歌并播放
ne = [i for i in items if i["source"] == "netease"][:1]
if ne:
    call("DELETE", "/queue")
    c, snap = call("POST", "/queue", {**ne[0]})
    print("add netease:", c, "queue_len=", len(snap.get("queue", [])))
    print("play netease:", call("POST", "/player/play", {})[0])
    for i in range(6):
        time.sleep(2)
        h = get("/health")
        e, ca = h["engine"], h["cache"]
        print("  t=%ds streaming=%s pkts=%s voice=%s cache_entries=%s bytes=%d" % (2 * (i + 1), e["streaming"], e["packets_sent"], e["voice_channel"], ca["entries"], ca["db_bytes"]))
    st = get("/state")
    print("  current:", (st.get("current") or {}).get("title"), "| paused:", st.get("paused"))
    call("POST", "/player/stop", {})

# 3) QQ 音乐搜索+点歌
code, s2 = call("GET", "/search?q=hello%20adele&source=qq_music")
qqs = s2.get("items", [])
print("search qq only: n=%d" % len(qqs))
qq = None
for it in qqs[:3]:
    if "Adele" in (it.get("artist") or ""):
        qq = it
        break
if qq:
    call("DELETE", "/queue")
    print("add qq:", qq["title"], qq["source_id"], call("POST", "/queue", qq)[0])
    print("play qq:", call("POST", "/player/play", {})[0])
    for i in range(5):
        time.sleep(2)
        h = get("/health")
        e, ca = h["engine"], h["cache"]
        print("  t=%ds streaming=%s pkts=%s cache_entries=%s bytes=%d" % (2 * (i + 1), e["streaming"], e["packets_sent"], ca["entries"], ca["db_bytes"]))
    print("  current:", (get("/state").get("current") or {}).get("title"))
    call("POST", "/player/stop", {})

# 4) 缓存淘汰测试：把上限临时压到 1MB，应清掉全部缓存并删除文件
print("cache before evict:", get("/health")["cache"])
code, r = call("POST", "/cache/evict", {"max_bytes": 1024})
print("evict->1024:", code, "removed=", r.get("removed"), "after=", r.get("stats"))
