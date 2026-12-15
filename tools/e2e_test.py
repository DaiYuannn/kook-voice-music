import json, urllib.request, http.cookiejar, time, sys

base = "http://127.0.0.1:8787/api/v1"
cj = http.cookiejar.CookieJar()
op = urllib.request.build_opener(urllib.request.HTTPCookieProcessor(cj))


def call(method, path, body=None):
    data = json.dumps(body).encode() if body is not None else None
    req = urllib.request.Request(base + path, data=data, method=method, headers={"Content-Type": "application/json"})
    try:
        r = op.open(req, timeout=10)
        return r.status, json.loads(r.read() or b"{}")
    except urllib.error.HTTPError as e:
        return e.code, json.loads(e.read() or b"{}")


def health():
    try:
        return json.loads(op.open(base + "/health", timeout=5).read())
    except Exception as e:
        return {"err": str(e)}


pw = sys.argv[1] if len(sys.argv) > 1 else ""
print("login", call("POST", "/auth/login", {"password": pw})[0])
_, s = call("GET", "/search?q=Tone")
items = s["items"]
print("search", [(i["title"], i["id"]) for i in items])
call("DELETE", "/queue")
for it in items[:2]:
    print("add", it["title"], call("POST", "/queue", {"local_id": it["id"]})[0])
st = call("GET", "/state")[1]
print("volume now", st.get("volume"), "paused", st.get("paused"), "cur", (st.get("current") or {}).get("title"))
print("play", call("POST", "/player/play", {})[0])
t0 = time.time()
for i in range(15):
    time.sleep(2)
    h = health()
    h2 = h.get("engine", {})
    _, st = call("GET", "/state")
    cur = (st.get("current") or {}).get("title")
    paused = st.get("paused")
    print(
        "t=%02ds cur=%s paused=%s streaming=%s pkts=%s voice=%s target=%s rev=%s"
        % (int(time.time() - t0) + 2, cur, paused, h2.get("streaming"), h2.get("packets_sent"), h2.get("voice_channel"), h2.get("voice_target"), st.get("revision"))
    )
    if i == 3:
        print("volume->30", call("PUT", "/player/volume", {"value": 30})[0])
    if i == 5:
        print("pause", call("POST", "/player/pause", {})[0])
    if i == 7:
        print("resume", call("POST", "/player/play", {})[0])
