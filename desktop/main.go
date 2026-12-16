package main

import (
	"crypto/rand"
	_ "embed"
	"encoding/json"
	"flag"
	"fmt"
	"io"
	"net"
	"net/http"
	"net/http/cookiejar"
	"net/http/httputil"
	"net/url"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"sync/atomic"
	"time"
)

//go:embed remote.html
var page []byte

// 编译期默认服务器地址（可选）：go build -ldflags "-X main.defaultSite=https://music.example.com"
var defaultSite = ""

// 解析顺序：-server 参数 > 环境变量 CRABBRO_SERVER > %APPDATA%\CrabBro\config.json 的 {"server":"..."} > defaultSite
func resolveSite(flagVal string) string {
	cands := []string{flagVal, os.Getenv("CRABBRO_SERVER")}
	if dir, err := os.UserConfigDir(); err == nil {
		cfgPath := filepath.Join(dir, "CrabBro", "config.json")
		if raw, err := os.ReadFile(cfgPath); err == nil {
			var cfg struct {
				Server string `json:"server"`
			}
			if json.Unmarshal(raw, &cfg) == nil {
				cands = append(cands, cfg.Server)
			}
		}
	}
	cands = append(cands, defaultSite)
	for _, c := range cands {
		if v := strings.TrimRight(strings.TrimSpace(c), "/"); v != "" {
			return v
		}
	}
	return ""
}

func main() {
	flagSite := flag.String("server", "", "KOOK Music 服务器地址，如 https://music.example.com")
	flag.Parse()
	site := resolveSite(*flagSite)
	if site == "" {
		msg := "未配置服务器地址。\n\n方式一：CrabBro.exe --server https://你的站点\n方式二：设置环境变量 CRABBRO_SERVER\n方式三：新建 %APPDATA%\\CrabBro\\config.json，内容为 {\"server\":\"https://你的站点\"}\n"
		_ = os.WriteFile("CrabBro-config.txt", []byte(msg), 0644)
		return
	}

	l, e := net.Listen("tcp4", "127.0.0.1:0")
	if e != nil {
		panic(e)
	}
	origin := "http://" + l.Addr().String()
	prefix := "/" + rand.Text() + "/"
	jar, _ := cookiejar.New(nil)
	client := http.Client{Jar: jar, Timeout: 25 * time.Second, CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse }}
	upstream, _ := url.Parse(site + "/ws")
	proxy := &httputil.ReverseProxy{Rewrite: func(pr *httputil.ProxyRequest) {
		target := *upstream
		target.RawQuery = pr.In.URL.RawQuery // 透传 ?token=
		pr.Out.URL = &target
		pr.Out.Host = upstream.Host
		pr.Out.Header.Del("Cookie")
		pr.Out.Header.Del("Authorization")
		pr.Out.Header.Set("Origin", site)
		for _, c := range jar.Cookies(upstream) {
			pr.Out.AddCookie(c)
		}
	}, ModifyResponse: func(r *http.Response) error { r.Header.Del("Set-Cookie"); return nil }}
	var connected atomic.Int64
	var last atomic.Int64
	last.Store(time.Now().Unix())
	// 白名单：key = "<api路径>|<方法>"；queue/{id} DELETE、accounts/* 另按前缀放行
	routes := map[string]bool{
		"state|GET": true, "stats|GET": true, "search|GET": true, "url/resolve|POST": true,
		"queue|POST": true, "queue|DELETE": true, "queue/reorder|PATCH": true,
		"player/play|POST": true, "player/pause|POST": true, "player/skip|POST": true,
		"player/stop|POST": true, "player/seek|PUT": true, "player/volume|PUT": true,
		"player/mode|PUT": true, "player/leave-voice|POST": true, "history|GET": true,
		"accounts|GET": true, "cache/evict|POST": true,
	}
	http.HandleFunc(prefix, func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Referrer-Policy", "no-referrer")
		w.Header().Set("Cache-Control", "no-store")
		w.Header().Set("X-Frame-Options", "DENY")
		w.Header().Set("Content-Security-Policy", "default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; connect-src 'self' ws://"+l.Addr().String()+"; img-src https: data:")
		if r.Host != l.Addr().String() || (r.Header.Get("Origin") != "" && r.Header.Get("Origin") != origin) {
			http.Error(w, "Forbidden", 403)
			return
		}
		p := strings.TrimPrefix(r.URL.Path, prefix)
		if p == "" && r.Method == "GET" {
			w.Header().Set("Content-Type", "text/html; charset=utf-8")
			w.Write(page)
			return
		}
		// 窗口控制：进入迷你/悬浮模式时最小化主窗口，退出时还原（仅本机页面调用）
		if p == "__win" && r.Method == http.MethodPost {
			var body struct {
				Action string `json:"action"`
			}
			_ = json.NewDecoder(io.LimitReader(r.Body, 128)).Decode(&body)
			ok := setMainWindow(body.Action)
			w.Header().Set("Content-Type", "application/json")
			fmt.Fprintf(w, `{"ok":%t}`, ok)
			return
		}
		if p == "ws" && r.Method == "GET" && r.Header.Get("Origin") == origin && strings.EqualFold(r.Header.Get("Upgrade"), "websocket") {
			connected.Add(1)
			defer connected.Add(-1)
			proxy.ServeHTTP(w, r)
			last.Store(time.Now().Unix())
			return
		}
		allowed := routes[p+"|"+r.Method]
		if !allowed && r.Method == http.MethodDelete && strings.HasPrefix(p, "queue/") && p != "queue/reorder" {
			allowed = true
		}
		if !allowed && strings.HasPrefix(p, "accounts/") && (r.Method == http.MethodGet || r.Method == http.MethodPost) {
			allowed = true
		}
		if r.Header.Get("X-Remote") != "1" || !allowed {
			http.NotFound(w, r)
			return
		}
		last.Store(time.Now().Unix())
		var body io.Reader
		if r.Method != "GET" {
			body = http.MaxBytesReader(w, r.Body, 65536)
		}
		req, err := http.NewRequestWithContext(r.Context(), r.Method, site+"/api/v1/"+p+"?"+r.URL.Query().Encode(), body)
		if err != nil {
			http.Error(w, "请求错误", 400)
			return
		}
		if body != nil {
			req.Header.Set("Content-Type", "application/json")
		}
		if v := r.Header.Get("X-Player-Revision"); v != "" {
			req.Header.Set("X-Player-Revision", v)
		}
		if v := r.Header.Get("X-Access-Token"); v != "" {
			req.Header.Set("X-Access-Token", v)
		}
		res, err := client.Do(req)
		if err != nil {
			http.Error(w, "点歌服务连接失败", 502)
			return
		}
		defer res.Body.Close()
		w.Header().Set("Content-Type", "application/json")
		w.WriteHeader(res.StatusCode)
		io.Copy(w, io.LimitReader(res.Body, 4<<20))
	})
	pageURL := origin + prefix
	if len(os.Args) > 1 && os.Args[1] == "test" {
		fmt.Println(pageURL)
	} else {
		launched := false
		for _, app := range []string{"Microsoft/Edge/Application/msedge.exe", "Google/Chrome/Application/chrome.exe"} {
			for _, root := range []string{"ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"} {
				if os.Getenv(root) == "" {
					continue
				}
				path := filepath.Join(os.Getenv(root), app)
				if exec.Command(path, "--app="+pageURL, "--window-size=412,678").Start() == nil {
					launched = true
					break
				}
			}
			if launched {
				break
			}
		}
		if !launched {
			exec.Command("rundll32.exe", "url.dll,FileProtocolHandler", pageURL).Start()
		}
	}
	go func() {
		for range time.Tick(10 * time.Second) {
			if connected.Load() == 0 && time.Now().Unix()-last.Load() > 180 {
				l.Close()
				return
			}
		}
	}()
	http.Serve(l, nil)
}
