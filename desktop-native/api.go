package main

import (
	"bufio"
	"bytes"
	"crypto/rand"
	"crypto/tls"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"image"
	_ "image/png"
	"io"
	"net"
	"net/http"
	"net/url"
	"strconv"
	"strings"
	"sync"
	"time"
)

const appVersion = "0.5.0-native"

// ---------------- 数据结构（对应服务端 Snapshot） ----------------

type Track struct {
	ID          string  `json:"id"`
	Source      string  `json:"source"`
	SourceID    *string `json:"source_id"`
	Title       string  `json:"title"`
	Artist      *string `json:"artist"`
	Album       *string `json:"album"`
	CoverURL    *string `json:"cover_url"`
	DurationMs  *int64  `json:"duration_ms"`
	RequestedBy string  `json:"requested_by"`
	Count       int     `json:"count"`
}

type CurrentTrack struct {
	Track
	StartedAtMs int64 `json:"started_at_ms"`
}

type State struct {
	Revision     uint64        `json:"revision"`
	Current      *CurrentTrack `json:"current"`
	Paused       bool          `json:"paused"`
	PositionMs   int64         `json:"position_ms"`
	StartedAtMs  *int64        `json:"started_at_ms"`
	Volume       int           `json:"volume"`
	RepeatMode   string        `json:"repeat_mode"`
	Shuffle      bool          `json:"shuffle"`
	Queue        []Track       `json:"queue"`
	Notice       *string       `json:"notice"`
	ServerTimeMs int64         `json:"server_time_ms"`
}

type SearchItem struct {
	Source     string  `json:"source"`
	SourceID   string  `json:"source_id"`
	Title      string  `json:"title"`
	Artist     *string `json:"artist"`
	Album      *string `json:"album"`
	DurationMs *int64  `json:"duration_ms"`
	CoverURL   *string `json:"cover_url"`
	VIP        bool    `json:"vip"`
}

type ResolvedMedia struct {
	Token      string  `json:"token"`
	Source     string  `json:"source"`
	Title      string  `json:"title"`
	Artist     *string `json:"artist"`
	DurationMs *int64  `json:"duration_ms"`
	CoverURL   *string `json:"cover_url"`
}

type ResultItem struct {
	Source     string
	SourceID   string
	Title      string
	Artist     *string
	Album      *string
	DurationMs *int64
	CoverURL   *string
	VIP        bool
	Token      string
}

type apiError struct {
	Status int
	Msg    string
}

func (e *apiError) Error() string { return e.Msg }

var errNeedToken = errors.New("need token")

// ---------------- HTTP Client ----------------

type Client struct {
	app      *App
	base     string
	token    string
	hc       *http.Client
	stopCh   chan struct{}
	closeOne sync.Once
}

func newClient(app *App, server, token string) *Client {
	return &Client{
		app:    app,
		base:   strings.TrimRight(server, "/"),
		token:  token,
		hc:     &http.Client{Timeout: 20 * time.Second},
		stopCh: make(chan struct{}),
	}
}

func (c *Client) close() {
	c.closeOne.Do(func() { close(c.stopCh) })
}

func (c *Client) do(method, path string, body any, rev uint64) (int, []byte, error) {
	var rdr io.Reader
	if body != nil {
		b, err := json.Marshal(body)
		if err != nil {
			return 0, nil, err
		}
		rdr = bytes.NewReader(b)
	}
	req, err := http.NewRequest(method, c.base+"/api/v1"+path, rdr)
	if err != nil {
		return 0, nil, err
	}
	if body != nil {
		req.Header.Set("Content-Type", "application/json")
	}
	req.Header.Set("User-Agent", "CrabBro-Native/"+appVersion)
	if c.token != "" {
		req.Header.Set("X-Access-Token", c.token)
	}
	if rev > 0 {
		req.Header.Set("X-Player-Revision", strconv.FormatUint(rev, 10))
	}
	resp, err := c.hc.Do(req)
	if err != nil {
		return 0, nil, err
	}
	defer resp.Body.Close()
	data, _ := io.ReadAll(io.LimitReader(resp.Body, 4<<20))
	return resp.StatusCode, data, nil
}

func (c *Client) errFrom(status int, data []byte) error {
	msg := ""
	var e struct {
		Error string `json:"error"`
	}
	if json.Unmarshal(data, &e) == nil {
		msg = e.Error
	}
	if msg == "" {
		msg = fmt.Sprintf("服务返回 %d", status)
	}
	return &apiError{Status: status, Msg: msg}
}

// post 把闭包投递到 UI 线程执行；旧 client 的迟到回调自动丢弃。
func (c *Client) post(fn func()) {
	c.app.post(func() {
		if c.app.cli != c {
			return
		}
		fn()
	})
}

func (c *Client) fail(err error) {
	msg := err.Error()
	if len(msg) > 140 {
		msg = msg[:140]
	}
	c.post(func() { c.app.toast("操作失败：" + msg) })
}

func (c *Client) authLost() {
	c.post(func() {
		c.app.needToken = true
		c.app.enterOnboarding("token", true)
	})
}

func (c *Client) postState(s *State) {
	c.post(func() { c.app.applyState(s) })
}

// ---------------- high level actions (异步，从 UI 线程调用) ----------------

func (c *Client) fetchState() {
	c.app.goSafe(func() {
		code, data, err := c.do("GET", "/state", nil, 0)
		if err != nil {
			c.post(func() { c.app.wsStatus = "offline"; c.app.invalidate() })
			return
		}
		if code == 401 {
			c.authLost()
			return
		}
		if code != 200 {
			c.fail(c.errFrom(code, data))
			return
		}
		var s State
		if json.Unmarshal(data, &s) == nil {
			c.postState(&s)
		}
	})
}

func (c *Client) action(method, path string, body any, rev uint64, okMsg string) {
	c.app.goSafe(func() {
		code, data, err := c.do(method, path, body, rev)
		if err != nil {
			c.fail(err)
			return
		}
		if code == 409 {
			c.post(func() { c.app.toast("队友刚更新，已同步") })
			c.fetchState()
			return
		}
		if code == 401 {
			c.authLost()
			return
		}
		if code != 200 {
			c.fail(c.errFrom(code, data))
			return
		}
		var s State
		if json.Unmarshal(data, &s) == nil {
			c.postState(&s)
		}
		if okMsg != "" {
			c.post(func() { c.app.toast(okMsg) })
		}
	})
}

func (c *Client) playPause(rev uint64, playing bool) {
	if playing {
		c.action("POST", "/player/pause", map[string]any{}, rev, "")
	} else {
		c.action("POST", "/player/play", map[string]any{}, rev, "")
	}
}

func (c *Client) skip(rev uint64) {
	c.action("POST", "/player/skip", map[string]any{}, rev, "")
}

func (c *Client) seek(ms int64, rev uint64) {
	c.action("PUT", "/player/seek", map[string]any{"position_ms": ms}, rev, "")
}

func (c *Client) setVolume(v int, rev uint64) {
	c.action("PUT", "/player/volume", map[string]any{"value": v}, rev, "")
}

func (c *Client) queueDelete(id string, rev uint64) {
	c.action("DELETE", "/queue/"+url.PathEscape(id), nil, rev, "已移出队列")
}

func (c *Client) queueAdd(ri ResultItem, rev uint64) {
	c.queueAddMode(ri, rev, "append", "已点歌")
}

func (c *Client) queueAddMode(ri ResultItem, rev uint64, mode, okMsg string) {
	body := map[string]any{"autoplay": true, "mode": mode, "requested_by": "桌面端"}
	if ri.Token != "" {
		body["token"] = ri.Token
	} else {
		body["source"] = ri.Source
		body["source_id"] = ri.SourceID
		body["title"] = ri.Title
		if ri.Artist != nil {
			body["artist"] = *ri.Artist
		}
		if ri.Album != nil {
			body["album"] = *ri.Album
		}
		if ri.CoverURL != nil {
			body["cover_url"] = *ri.CoverURL
		}
		if ri.DurationMs != nil {
			body["duration_ms"] = *ri.DurationMs
		}
	}
	c.action("POST", "/queue", body, rev, okMsg)
}

func (c *Client) queueAction(id, action string, rev uint64) {
	c.action("PATCH", "/queue/"+url.PathEscape(id), map[string]any{"action": action}, rev, "")
}

func (c *Client) favorite(ri ResultItem) {
	if ri.SourceID == "" {
		c.post(func() { c.app.toast("该曲目缺少来源 id，无法收藏") })
		return
	}
	body := map[string]any{
		"source": ri.Source, "source_id": ri.SourceID, "title": ri.Title,
		"requested_by": "桌面端",
	}
	if ri.Artist != nil {
		body["artist"] = *ri.Artist
	}
	if ri.Album != nil {
		body["album"] = *ri.Album
	}
	if ri.CoverURL != nil {
		body["cover_url"] = *ri.CoverURL
	}
	if ri.DurationMs != nil {
		body["duration_ms"] = *ri.DurationMs
	}
	c.app.goSafe(func() {
		code, data, err := c.do("POST", "/favorites", body, 0)
		if err != nil {
			c.fail(err)
			return
		}
		if code != 200 {
			c.fail(c.errFrom(code, data))
			return
		}
		c.post(func() { c.app.toast("已收藏") })
	})
}

type lyricLine struct {
	T    int64  `json:"t"`
	Text string `json:"text"`
	Tr   string `json:"tr"`
}

type lyricResp struct {
	Supported bool        `json:"supported"`
	Plain     bool        `json:"plain"`
	Lines     []lyricLine `json:"lines"`
	Text      string      `json:"text"`
	Message   string      `json:"message"`
}

func (c *Client) fetchLyrics(source, sourceID string) {
	if sourceID == "" || (source != "netease" && source != "qq_music") {
		return
	}
	key := source + ":" + sourceID
	c.app.goSafe(func() {
		code, data, err := c.do("GET", "/lyrics?source="+url.QueryEscape(source)+"&source_id="+url.QueryEscape(sourceID), nil, 0)
		if err != nil || code != 200 {
			return
		}
		var r lyricResp
		if json.Unmarshal(data, &r) != nil {
			return
		}
		c.post(func() {
			if r.Supported && len(r.Lines) > 0 {
				c.app.lyrics = r.Lines
				c.app.lyricsKey = key
			} else if c.app.lyricsKey == key {
				c.app.lyrics = nil
			}
			c.app.invalidate()
		})
	})
}

type inviteResp struct {
	URL          string `json:"url"`
	QRPNGBase64  string `json:"qr_png_base64"`
	ExpiresAt    int64  `json:"expires_at"`
	AuthRequired bool   `json:"auth_required"`
}

func (c *Client) fetchInvite() {
	c.app.goSafe(func() {
		code, data, err := c.do("POST", "/invite", map[string]any{"ttl_hours": 24}, 0)
		if err != nil {
			c.fail(err)
			c.post(func() { c.app.shareBusy = false; c.app.invalidate() })
			return
		}
		if code != 200 {
			c.post(func() { c.app.shareBusy = false; c.app.shareErr = "生成失败"; c.app.invalidate() })
			return
		}
		var r inviteResp
		if json.Unmarshal(data, &r) != nil {
			c.post(func() { c.app.shareBusy = false; c.app.invalidate() })
			return
		}
		raw, derr := base64.StdEncoding.DecodeString(r.QRPNGBase64)
		var art *coverArt
		var img image.Image
		if derr == nil {
			if m, _, e := image.Decode(bytes.NewReader(raw)); e == nil {
				img = m
				art = toBGRA(img)
			}
		}
		c.post(func() {
			c.app.shareBusy = false
			c.app.shareURL = r.URL
			c.app.shareExpires = r.ExpiresAt
			c.app.shareErr = ""
			if art != nil {
				c.app.coverCache["share://qr"] = art
			}
			c.app.invalidate()
		})
	})
}

type audioResp struct {
	Settings struct {
		Normalize  bool      `json:"normalize"`
		TargetLufs float64   `json:"target_lufs"`
		EqPreset   string    `json:"eq_preset"`
		EqGains    []float64 `json:"eq_gains"`
		BassBoost  float64   `json:"bass_boost"`
	} `json:"settings"`
}

func (c *Client) fetchAudio() {
	c.app.goSafe(func() {
		code, data, err := c.do("GET", "/player/audio", nil, 0)
		if err != nil || code != 200 {
			return
		}
		var r audioResp
		if json.Unmarshal(data, &r) != nil {
			return
		}
		c.post(func() {
			c.app.audioPreset = r.Settings.EqPreset
			c.app.audioNormalize = r.Settings.Normalize
			c.app.audioLoaded = true
		})
	})
}

func (c *Client) putAudio(body map[string]any, okMsg string) {
	c.app.goSafe(func() {
		code, data, err := c.do("PUT", "/player/audio", body, 0)
		if err != nil {
			c.fail(err)
			return
		}
		if code != 200 {
			c.fail(c.errFrom(code, data))
			return
		}
		var r audioResp
		if json.Unmarshal(data, &r) == nil {
			c.post(func() {
				c.app.audioPreset = r.Settings.EqPreset
				c.app.audioNormalize = r.Settings.Normalize
				if okMsg != "" {
					c.app.toast(okMsg)
				}
				c.app.invalidate()
			})
		}
	})
}

func (c *Client) search(q string) {
	c.app.goSafe(func() {
		code, data, err := c.do("GET", "/search?q="+url.QueryEscape(q)+"&source=all", nil, 0)
		if err != nil {
			c.post(func() {
				c.app.searching = false
				c.app.toast("搜索失败：" + err.Error())
				c.app.invalidate()
			})
			return
		}
		if code == 401 {
			c.authLost()
			return
		}
		if code != 200 {
			c.fail(c.errFrom(code, data))
			return
		}
		var resp struct {
			Items    []SearchItem `json:"items"`
			Warnings []string     `json:"warnings"`
		}
		_ = json.Unmarshal(data, &resp)
		items := make([]ResultItem, 0, len(resp.Items))
		for _, it := range resp.Items {
			items = append(items, ResultItem{
				Source: it.Source, SourceID: it.SourceID, Title: it.Title,
				Artist: it.Artist, Album: it.Album, DurationMs: it.DurationMs,
				CoverURL: it.CoverURL, VIP: it.VIP,
			})
		}
		warn := strings.Join(resp.Warnings, "；")
		c.post(func() {
			c.app.searching = false
			c.app.results = items
			c.app.resultsErr = ""
			c.app.tab = "search"
			c.app.scroll = 0
			c.app.cacheSearch(q, items)
			if len(items) == 0 {
				if warn != "" {
					c.app.resultsErr = "没搜到（" + warn + "）"
				} else {
					c.app.resultsErr = "没有找到歌曲"
				}
			} else if warn != "" {
				c.app.toast(warn)
			}
			c.app.invalidate()
		})
	})
}

func (c *Client) resolve(raw string) {
	c.app.goSafe(func() {
		code, data, err := c.do("POST", "/url/resolve", map[string]any{"url": raw}, 0)
		if err != nil {
			c.post(func() {
				c.app.searching = false
				c.app.toast("解析失败：" + err.Error())
				c.app.invalidate()
			})
			return
		}
		if code == 401 {
			c.authLost()
			return
		}
		if code != 200 {
			c.post(func() {
				c.app.searching = false
				c.app.resultsErr = ""
				msg := c.errFrom(code, data).Error()
				c.app.toast("解析失败：" + msg)
				c.app.invalidate()
			})
			return
		}
		var m ResolvedMedia
		_ = json.Unmarshal(data, &m)
		c.post(func() {
			c.app.searching = false
			c.app.results = []ResultItem{{
				Source: m.Source, Title: m.Title, Artist: m.Artist,
				DurationMs: m.DurationMs, CoverURL: m.CoverURL, Token: m.Token,
			}}
			c.app.resultsErr = ""
			c.app.tab = "search"
			c.app.scroll = 0
			c.app.invalidate()
		})
	})
}

// ---------------- WebSocket 客户端（标准库手写 RFC6455） ----------------

type wsConn struct {
	conn net.Conn
	br   *bufio.Reader
}

func (c *Client) wsURL() string {
	u, err := url.Parse(c.base)
	if err != nil {
		return ""
	}
	scheme := "ws"
	if u.Scheme == "https" {
		scheme = "wss"
	}
	q := ""
	if c.token != "" {
		q = "?token=" + url.QueryEscape(c.token)
	}
	return scheme + "://" + u.Host + "/ws" + q
}

func (c *Client) dialWS() (*wsConn, error) {
	u, err := url.Parse(c.base)
	if err != nil {
		return nil, err
	}
	host := u.Host
	if u.Port() == "" {
		if u.Scheme == "https" {
			host += ":443"
		} else {
			host += ":80"
		}
	}
	d := net.Dialer{Timeout: 6 * time.Second}
	conn, err := d.Dial("tcp", host)
	if err != nil {
		return nil, err
	}
	if u.Scheme == "https" {
		tc := tls.Client(conn, &tls.Config{ServerName: u.Hostname(), NextProtos: []string{"http/1.1"}})
		_ = tc.SetDeadline(time.Now().Add(8 * time.Second))
		if err := tc.Handshake(); err != nil {
			conn.Close()
			return nil, err
		}
		_ = tc.SetDeadline(time.Time{})
		conn = tc
	}
	key := make([]byte, 16)
	_, _ = rand.Read(key)
	path := "/ws"
	if c.token != "" {
		path += "?token=" + url.QueryEscape(c.token)
	}
	req := "GET " + path + " HTTP/1.1\r\n" +
		"Host: " + u.Host + "\r\n" +
		"Upgrade: websocket\r\n" +
		"Connection: Upgrade\r\n" +
		"Sec-WebSocket-Key: " + base64.StdEncoding.EncodeToString(key) + "\r\n" +
		"Sec-WebSocket-Version: 13\r\n" +
		"User-Agent: CrabBro-Native/" + appVersion + "\r\n\r\n"
	_ = conn.SetDeadline(time.Now().Add(8 * time.Second))
	if _, err := io.WriteString(conn, req); err != nil {
		conn.Close()
		return nil, err
	}
	br := bufio.NewReaderSize(conn, 8192)
	resp, err := http.ReadResponse(br, &http.Request{Method: "GET"})
	if err != nil {
		conn.Close()
		return nil, err
	}
	if resp.StatusCode == 401 {
		conn.Close()
		return nil, errNeedToken
	}
	if resp.StatusCode != 101 {
		conn.Close()
		return nil, fmt.Errorf("WS 握手失败 HTTP %d", resp.StatusCode)
	}
	_ = conn.SetDeadline(time.Time{})
	return &wsConn{conn: conn, br: br}, nil
}

func (w *wsConn) readFrame() (byte, bool, []byte, error) {
	var hdr [2]byte
	if _, err := io.ReadFull(w.br, hdr[:]); err != nil {
		return 0, false, nil, err
	}
	fin := hdr[0]&0x80 != 0
	op := hdr[0] & 0x0f
	masked := hdr[1]&0x80 != 0
	ln := int64(hdr[1] & 0x7f)
	switch ln {
	case 126:
		var b [2]byte
		if _, err := io.ReadFull(w.br, b[:]); err != nil {
			return 0, false, nil, err
		}
		ln = int64(b[0])<<8 | int64(b[1])
	case 127:
		var b [8]byte
		if _, err := io.ReadFull(w.br, b[:]); err != nil {
			return 0, false, nil, err
		}
		ln = 0
		for _, x := range b {
			ln = ln<<8 | int64(x)
		}
	}
	if ln < 0 || ln > 32<<20 {
		return 0, false, nil, errors.New("WS 帧过大")
	}
	var mask [4]byte
	if masked {
		if _, err := io.ReadFull(w.br, mask[:]); err != nil {
			return 0, false, nil, err
		}
	}
	buf := make([]byte, ln)
	if _, err := io.ReadFull(w.br, buf); err != nil {
		return 0, false, nil, err
	}
	if masked {
		for i := range buf {
			buf[i] ^= mask[i%4]
		}
	}
	return op, fin, buf, nil
}

func (w *wsConn) writeFrame(op byte, payload []byte) error {
	var head []byte
	head = append(head, 0x80|op)
	mask := make([]byte, 4)
	_, _ = rand.Read(mask)
	n := len(payload)
	switch {
	case n < 126:
		head = append(head, 0x80|byte(n))
	case n <= 65535:
		head = append(head, 0x80|126, byte(n>>8), byte(n))
	default:
		head = append(head, 0x80|127, 0, 0, 0, 0, byte(n>>24), byte(n>>16), byte(n>>8), byte(n))
	}
	head = append(head, mask...)
	out := make([]byte, len(head)+n)
	copy(out, head)
	for i, b := range payload {
		out[len(head)+i] = b ^ mask[i%4]
	}
	_, err := w.conn.Write(out)
	return err
}

func (c *Client) run() {
	c.post(func() {
		c.app.wsStatus = "connecting"
		c.app.invalidate()
	})
	c.fetchState()
	backoff := time.Second
	for {
		select {
		case <-c.stopCh:
			return
		default:
		}
		everOnline, err := c.wsSession()
		if errors.Is(err, errNeedToken) {
			c.authLost()
			return
		}
		select {
		case <-c.stopCh:
			return
		default:
		}
		c.post(func() {
			c.app.wsStatus = "offline"
			c.app.invalidate()
		})
		if everOnline {
			backoff = time.Second
		}
		select {
		case <-c.stopCh:
			return
		case <-time.After(backoff):
		}
		backoff *= 2
		if backoff > 30*time.Second {
			backoff = 30 * time.Second
		}
	}
}

func (c *Client) wsSession() (bool, error) {
	w, err := c.dialWS()
	if err != nil {
		return false, err
	}
	defer w.conn.Close()
	everOnline := false
	c.app.goSafe(func() {
		<-c.stopCh
		_ = w.conn.Close()
	})
	var frag []byte
	for {
		_ = w.conn.SetReadDeadline(time.Now().Add(60 * time.Second))
		op, fin, payload, err := w.readFrame()
		if err != nil {
			return everOnline, err
		}
		switch op {
		case 0x9: // ping
			_ = w.writeFrame(0xA, payload)
			continue
		case 0xA:
			continue
		case 0x8:
			_ = w.writeFrame(0x8, nil)
			return everOnline, io.EOF
		case 0x1, 0x2, 0x0:
			if op != 0x0 {
				frag = frag[:0]
			}
			frag = append(frag, payload...)
			if !fin {
				continue
			}
			var env struct {
				Type string          `json:"type"`
				Data json.RawMessage `json:"data"`
			}
			if err := json.Unmarshal(frag, &env); err != nil {
				continue
			}
			if env.Type == "hello" || env.Type == "state" {
				var s State
				if json.Unmarshal(env.Data, &s) == nil {
					everOnline = true
					c.post(func() {
						c.app.wsStatus = "online"
						c.app.needToken = false
						c.app.applyState(&s)
					})
				}
			}
		}
	}
}
