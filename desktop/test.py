"""Offline integration check. Run with Go and Python Playwright Chromium installed."""
import json
import os
import subprocess
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import urlsplit, parse_qs

from playwright.sync_api import sync_playwright, expect

state = dict(queue=[], current=None, volume=30, position_ms=0, paused=False)
song = dict(title="夜航", artist="测试", duration_ms=180000, source="qq", source_id="1")
calls = []
errors = []


class Mock(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        url = urlsplit(self.path)
        endpoint = url.path.removeprefix("/api/v1/")
        if self.headers.get("Transfer-Encoding") == "chunked":
            body = bytearray()
            while size := int(self.rfile.readline(), 16):
                body.extend(self.rfile.read(size))
                self.rfile.readline()
            self.rfile.readline()
        else:
            body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
        data = json.loads(body or b"{}")
        calls.append((self.command, endpoint, data))
        result = state
        status = 200
        if endpoint == "state":
            if "session=ok" not in self.headers.get("Cookie", ""):
                status = 401
        elif endpoint == "auth/login":
            assert data == {"password": "test"}
            result = {"ok": True}
        elif endpoint == "search":
            q = parse_qs(url.query)["q"][0]
            result = {"items": [song] if q == "夜航" else []}
        elif endpoint == "url/resolve":
            assert data["url"] == "BV1EYWV6hErp"
            result = dict(song, title="现场", token="mock")
        elif endpoint == "queue":
            if data.get("token") == "mock":
                state["queue"].append(dict(song, title="现场", id="2"))
            else:
                assert data["source_id"] == "1"
                state["queue"].append(dict(song, id="1"))
        elif endpoint == "player/play":
            state.update(current=state["current"] or state["queue"].pop(0), paused=False)
        elif endpoint == "player/pause":
            state.update(paused=True)
        elif endpoint == "player/skip":
            state.update(current=state["queue"].pop(0), position_ms=0)
        elif endpoint == "player/volume":
            state.update(volume=data["value"])
        elif endpoint == "player/seek":
            state.update(position_ms=data["position_ms"])
        else:
            status = 404
        self.send_response(status)
        if endpoint == "auth/login":
            self.send_header("Set-Cookie", "session=ok; Path=/; HttpOnly")
        self.end_headers()
        self.wfile.write(json.dumps(result).encode())

    do_POST = do_PUT = do_GET


def run(browser, url):
    pages = [browser.new_page(viewport={"width": 380, "height": 595}) for _ in range(2)]
    a, b = pages
    for page in pages:
        page.set_default_timeout(6000)
        page.on("pageerror", lambda error: errors.append(str(error)))
        page.goto(url)
    expect(a.locator("#go")).to_have_text("登录")
    for page in pages:
        expect(page.locator("#go")).to_have_text("登录")
        page.fill("#q", "test")
        page.click("#go")
        expect(page.locator("#status")).to_contain_text("已同步")
    assert a.is_disabled("#play")
    a.fill("#q", "空")
    a.click("#go")
    expect(a.locator("#list")).to_have_text("没有找到歌曲")
    a.click("#back")
    a.fill("#q", "夜航")
    a.click("#go")
    expect(a.locator(".row button")).to_be_visible()
    baseline = len([x for x in calls if x[1] == "search"])
    a.click("#back")
    a.click("#go")
    expect(a.locator(".row button")).to_be_visible()
    assert len([x for x in calls if x[1] == "search"]) == baseline
    a.click(".row button")
    expect(b.locator("#title")).to_have_text("夜航")
    b.click("#play")
    expect(a.locator("#src")).to_contain_text("已暂停")
    a.click("#play")
    expect(a.locator("#src")).to_contain_text("播放中")
    a.click("#seek")
    expect(b.locator("#pos")).to_have_text("1:30")
    a.fill("#q", "分享 BV1EYWV6hErp")
    a.click("#go")
    a.click(".row button")
    expect(b.locator(".row b")).to_have_text("现场")
    a.click("#mute")
    expect(a.locator("#level")).to_have_text("0%")
    a.click("#mute")
    expect(a.locator("#level")).to_have_text("30%")
    a.click("#skip")
    expect(b.locator("#title")).to_have_text("现场")
    assert not state["queue"]
    a.bring_to_front()
    a.click("#pin")
    a.wait_for_function("!!documentPictureInPicture.window?.document.querySelector('#pin')")
    a.evaluate("documentPictureInPicture.window.document.querySelector('#pin').click()")
    a.click("#vol")
    expect(b.locator("#level")).to_have_text("50%")
    assert not errors, errors
    print("PASS", sorted(set((m, p) for m, p, _ in calls)))


if __name__ == "__main__":
    with ThreadingHTTPServer(("127.0.0.1", 0), Mock) as server, tempfile.TemporaryDirectory() as tmp:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        base = Path(__file__).resolve().parent
        src = (base / "main.go").read_text()
        origin = f"http://127.0.0.1:{server.server_port}"
        assert 'var defaultSite = ""' in src
        dest = Path(tmp)
        (dest / "main.go").write_text(src.replace('var defaultSite = ""', f'var defaultSite = "{origin}"'))
        (dest / "remote.html").write_bytes((base / "remote.html").read_bytes())
        exe = dest / "test.exe"
        subprocess.run(["go", "build", "-o", str(exe), "main.go"], cwd=tmp, check=True)
        proc = subprocess.Popen([str(exe), "test"], stdout=subprocess.PIPE)
        try:
            with sync_playwright() as pw:
                browser = pw.chromium.launch(executable_path=os.getenv("CHROMIUM"))
                run(browser, proc.stdout.readline().decode().strip())
                browser.close()
        finally:
            proc.terminate()
            proc.wait()
            server.shutdown()
