package main

import (
	"encoding/json"
	"os"
	"path/filepath"
	"strings"
)

type Config struct {
	Server      string `json:"server"`
	Token       string `json:"token,omitempty"`
	CloseToTray *bool  `json:"closeToTray,omitempty"`
	Hotkeys     *bool  `json:"hotkeys,omitempty"`
	// 记住窗口位置/尺寸：[x, y, w, h]
	MainRect []int32 `json:"mainRect,omitempty"`
	MiniRect []int32 `json:"miniRect,omitempty"`
	DockRect []int32 `json:"dockRect,omitempty"`
	// 媒体键控制（默认开启；可能与其他播放器冲突，可在设置里关闭）
	MediaKeys *bool `json:"mediaKeys,omitempty"`
}

func configDir() string {
	if d, err := os.UserConfigDir(); err == nil && d != "" {
		return filepath.Join(d, "CrabBro")
	}
	if d, err := os.UserHomeDir(); err == nil {
		return filepath.Join(d, ".crabbro")
	}
	return "."
}

func configPath() string { return filepath.Join(configDir(), "config.json") }

func loadConfig() Config {
	var c Config
	raw, err := os.ReadFile(configPath())
	if err != nil {
		return c
	}
	_ = json.Unmarshal(raw, &c)
	c.Server = normalizeServer(c.Server)
	c.Token = strings.TrimSpace(c.Token)
	return c
}

func saveConfig(c Config) error {
	if err := os.MkdirAll(configDir(), 0o700); err != nil {
		return err
	}
	raw, err := json.MarshalIndent(c, "", "  ")
	if err != nil {
		return err
	}
	return os.WriteFile(configPath(), raw, 0o600)
}

func (c Config) closeToTray() bool {
	return c.CloseToTray == nil || *c.CloseToTray
}

func (c Config) hotkeysEnabled() bool {
	return c.Hotkeys != nil && *c.Hotkeys
}

func (c Config) mediaKeysEnabled() bool {
	return c.MediaKeys == nil || *c.MediaKeys
}

// normalizeServer 接受 "music.example.com" / "https://music.example.com/#join" 等输入，
// 规范成 scheme://host[:port]。
func normalizeServer(in string) string {
	s := strings.TrimSpace(in)
	if s == "" {
		return ""
	}
	// 去掉包裹引号
	s = strings.Trim(s, "\"'")
	if !strings.Contains(s, "://") {
		s = "https://" + s
	}
	// 从可能粘贴的文本中取第一个 http(s) 链接
	if i := strings.Index(s, "http"); i > 0 {
		s = s[i:]
	}
	if j := strings.IndexAny(s, " \t\r\n，。;\"'"); j > 0 {
		s = s[:j]
	}
	// 去掉 fragment
	if i := strings.IndexByte(s, '#'); i >= 0 {
		s = s[:i]
	}
	u := strings.TrimRight(s, "/")
	// 只保留 scheme://host[:port]
	if p := strings.Index(u, "://"); p >= 0 {
		rest := u[p+3:]
		if k := strings.IndexByte(rest, '/'); k >= 0 {
			rest = rest[:k]
		}
		return strings.ToLower(u[:p]) + "://" + rest
	}
	return u
}
