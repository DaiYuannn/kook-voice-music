//go:build windows

package main

import (
	"fmt"
	"math"
	"strings"
	"time"
	"unsafe"
)

// ---------------- 颜色 / 字体 ----------------

const (
	cBg      = 0x0c1218
	cPanel   = 0x121b23
	cPanel2  = 0x18232d
	cPanel3  = 0x21303b
	cBorder  = 0x273743
	cText    = 0xeef4f8
	cDim     = 0x9db0bd
	cFaint   = 0x66798a
	cAccent  = 0x5ee6c0
	cAccentD = 0x3fd1a8
	cWarn    = 0xf5b942
	cDanger  = 0xf87171
	cInk     = 0x062a22
)

const (
	iconPlay  = "\uE768"
	iconPause = "\uE769"
	iconNext  = "\uE893"
	iconGear  = "\uE713"
	iconExpand = "\uE740"
	iconSearch = "\uE721"
	iconVol   = "\uE767"
)

func (a *App) S(v int) int32 {
	if a.dpi <= 0 {
		return int32(v)
	}
	return int32(math.Round(float64(v) * float64(a.dpi) / 96.0))
}

func (a *App) initFonts() {
	if a.fonts != nil {
		for _, f := range a.fonts {
			pDeleteObject.Call(f)
		}
	}
	a.fonts = map[string]uintptr{
		"text":   newFont(a.S(13), 400, "Microsoft YaHei UI"),
		"bold":   newFont(a.S(13), 700, "Microsoft YaHei UI"),
		"small":  newFont(a.S(11), 400, "Microsoft YaHei UI"),
		"title":  newFont(a.S(18), 700, "Microsoft YaHei UI"),
		"h1":     newFont(a.S(24), 700, "Microsoft YaHei UI"),
		"icon":   newFont(a.S(14), 400, "Segoe MDL2 Assets"),
		"iconLg": newFont(a.S(20), 400, "Segoe MDL2 Assets"),
		"iconSm": newFont(a.S(11), 400, "Segoe MDL2 Assets"),
	}
	if a.hEdit != 0 {
		pSendMessageW.Call(a.hEdit, wmSetFont, a.fonts["text"], 1)
	}
}

// ---------------- 绘制小工具 ----------------

func (a *App) fill(hdc uintptr, r RECT, color uint32) { fillRectColor(hdc, r, colorHex(color)) }

func (a *App) round(hdc uintptr, r RECT, rad int32, color uint32) {
	fillRoundRect(hdc, r, a.S(int(rad)), colorHex(color))
}

func (a *App) roundStroke(hdc uintptr, r RECT, rad int32, color uint32, w int32) {
	strokeRoundRect(hdc, r, a.S(int(rad)), colorHex(color), a.S(int(w)))
}

func (a *App) text(hdc uintptr, s string, r RECT, font string, color uint32, flags uint32) {
	drawTextW(hdc, s, r, a.fonts[font], colorHex(color), flags)
}

func (a *App) icon(hdc uintptr, glyph string, cx, cy int32, font string, color uint32) {
	w := a.S(28)
	h := a.S(28)
	r := RECT{cx - w/2, cy - h/2, cx + w/2, cy + h/2}
	drawTextW(hdc, glyph, r, a.fonts[font], colorHex(color), dtSingleLine|dtVCenter|dtCenter)
}

func (a *App) addHit(r RECT, action string, arg int) {
	if r.Right <= r.Left || r.Bottom <= r.Top {
		return
	}
	a.hits = append(a.hits, Hit{Rect: r, Action: action, Arg: arg})
}

func (a *App) isHover(action string, arg int) bool {
	return a.hover == fmt.Sprintf("%s:%d", action, arg)
}

func (a *App) button(hdc uintptr, r RECT, label, action string, arg int, style string) {
	hover := a.isHover(action, arg)
	bg := uint32(cPanel2)
	fg := uint32(cText)
	border := uint32(cBorder)
	switch style {
	case "primary":
		bg = cAccent
		if hover {
			bg = cAccentD
		}
		fg = cInk
		border = 0
	case "ghost":
		bg = cPanel2
		if hover {
			bg = cPanel3
		}
	case "border":
		bg = cBg
		if hover {
			bg = cPanel2
		}
	}
	a.round(hdc, r, 8, bg)
	if border != 0 {
		a.roundStroke(hdc, r, 8, border, 1)
	}
	a.text(hdc, label, r, "bold", fg, dtSingleLine|dtVCenter|dtCenter)
	a.addHit(r, action, arg)
}

func (a *App) iconButton(hdc uintptr, r RECT, glyph, action string, arg int, accent bool) {
	hover := a.isHover(action, arg)
	bg := uint32(cPanel2)
	if hover {
		bg = cPanel3
	}
	if accent {
		bg = cAccent
		if hover {
			bg = cAccentD
		}
	}
	a.round(hdc, r, int32(int(r.Bottom-r.Top)/2/2+2), bg)
	fg := uint32(cText)
	if accent {
		fg = cInk
	}
	font := "icon"
	if r.Bottom-r.Top >= a.S(38) {
		font = "iconLg"
	}
	a.icon(hdc, glyph, (r.Left+r.Right)/2, (r.Top+r.Bottom)/2, font, fg)
	a.addHit(r, action, arg)
}

func (a *App) drawCover(hdc uintptr, r RECT, url string, radius int32) {
	if art := a.coverCache[url]; art != nil && art.W > 0 {
		rgn, _, _ := pCreateRoundRectRgn.Call(uintptr(r.Left), uintptr(r.Top), uintptr(r.Right+1), uintptr(r.Bottom+1), uintptr(a.S(int(radius))*2), uintptr(a.S(int(radius))*2))
		saved, _, _ := pSaveDC.Call(hdc)
		pSelectClipRgn.Call(hdc, rgn)
		bmi := BITMAPINFOHEADER{Size: 40, Width: int32(art.W), Height: -int32(art.H), Planes: 1, BitCount: 32}
		pStretchDIBits.Call(hdc, uintptr(r.Left), uintptr(r.Top), uintptr(r.Right-r.Left), uintptr(r.Bottom-r.Top),
			0, 0, uintptr(art.W), uintptr(art.H), uintptr(unsafe.Pointer(&art.Px[0])), uintptr(unsafe.Pointer(&bmi)), dibRGB, srcCopy)
		pRestoreDC.Call(hdc, saved)
		pDeleteObject.Call(rgn)
		return
	}
	a.round(hdc, r, radius, cPanel3)
	a.icon(hdc, "\uE8D6", (r.Left+r.Right)/2, (r.Top+r.Bottom)/2, "iconLg", cFaint)
}

func (a *App) bar(hdc uintptr, r RECT, pct float64, active bool) {
	if pct < 0 {
		pct = 0
	}
	if pct > 1 {
		pct = 1
	}
	a.round(hdc, r, int32(int((r.Bottom-r.Top)/2)+1), cPanel3)
	if pct > 0 {
		fr := r
		w := r.Right - r.Left
		fr.Right = r.Left + int32(float64(w)*pct)
		if fr.Right <= fr.Left {
			fr.Right = fr.Left + 1
		}
		a.round(hdc, fr, int32(int((r.Bottom-r.Top)/2)+1), cAccent)
	}
	if active {
		cx := r.Left + int32(float64(r.Right-r.Left)*pct)
		cy := (r.Top + r.Bottom) / 2
		fillCircle(hdc, cx, cy, a.S(5), colorHex(cText))
	}
}

func sourceLabel(s string) string {
	switch s {
	case "netease":
		return "网易云"
	case "huawei":
		return "华为音乐"
	case "qq_music":
		return "QQ音乐"
	case "bilibili":
		return "B站"
	case "local":
		return "本地"
	}
	if s == "" {
		return "在线"
	}
	return s
}

func fmtTime(ms int64) string {
	if ms < 0 {
		ms = 0
	}
	total := ms / 1000
	return fmt.Sprintf("%d:%02d", total/60, total%60)
}

func ptrStr(p *string) string {
	if p == nil {
		return ""
	}
	return *p
}

func dashIfEmpty(s string) string {
	if strings.TrimSpace(s) == "" {
		return "—"
	}
	return s
}

// ---------------- 主绘制 ----------------

func (a *App) ensureMemoryDC(hdc uintptr, w, h int32) uintptr {
	if a.memDC == 0 || a.memW != w || a.memH != h {
		if a.memBmp != 0 {
			pDeleteObject.Call(a.memBmp)
		}
		if a.memDC != 0 {
			pDeleteDC.Call(a.memDC)
		}
		a.memDC, _, _ = pCreateCompatibleDC.Call(hdc)
		a.memBmp, _, _ = pCreateCompatibleBitmap.Call(hdc, uintptr(w), uintptr(h))
		pSelectObject.Call(a.memDC, a.memBmp)
		a.memW, a.memH = w, h
	}
	return a.memDC
}

func (a *App) paintWindow(hdc uintptr, dirty RECT) {
	var rc RECT
	pGetClientRect.Call(a.hwnd, uintptr(unsafe.Pointer(&rc)))
	w, h := rc.Right, rc.Bottom
	if w <= 0 || h <= 0 {
		return
	}
	mdc := a.ensureMemoryDC(hdc, w, h)
	a.hits = nil
	a.fill(mdc, rc, cBg)

	a.seekRect = RECT{}
	a.volRect = RECT{}
	if a.mode == "dock" {
		a.paintDock(mdc, w, h)
	} else if a.mode == "compact" {
		a.paintCompact(mdc, w, h)
	} else if a.shareOpen {
		a.paintShare(mdc, w, h)
	} else if a.onboarding {
		a.paintOnboarding(mdc, w, h)
	} else if a.settingsOpen {
		a.paintSettings(mdc, w, h)
	} else {
		a.paintMain(mdc, w, h)
	}

	// 只把脏区域拷回屏幕
	pBitBlt.Call(hdc, uintptr(dirty.Left), uintptr(dirty.Top), uintptr(dirty.Right-dirty.Left), uintptr(dirty.Bottom-dirty.Top),
		mdc, uintptr(dirty.Left), uintptr(dirty.Top), srcCopy)
}

func (a *App) paintMain(hdc uintptr, w, h int32) {
	p := a.S(14)

	// 顶栏
	topY := a.S(10)
	topH := a.S(28)
	statusText := "连接中"
	statusColor := uint32(cWarn)
	switch a.wsStatus {
	case "online":
		statusText = "实时同步"
		statusColor = cAccent
	case "offline":
		statusText = "重连中…"
		statusColor = cWarn
	}
	fillCircle(hdc, p+a.S(5), topY+topH/2, a.S(4), colorHex(statusColor))
	a.text(hdc, statusText, RECT{p + a.S(15), topY, p + a.S(140), topY + topH}, "bold", cText, dtSingleLine|dtVCenter|dtLeft)

	setBtnW := a.S(54)
	gearBtn := RECT{w - p - setBtnW, topY, w - p, topY + topH}
	miniBtn := RECT{gearBtn.Left - a.S(6) - setBtnW, topY, gearBtn.Left - a.S(6), topY + topH}
	shareW := a.S(44)
	shareBtn := RECT{miniBtn.Left - a.S(6) - shareW, topY, miniBtn.Left - a.S(6), topY + topH}
	a.button(hdc, shareBtn, "扫码", "share_open", 0, "ghost")
	a.button(hdc, miniBtn, "迷你", "mini", 0, "ghost")
	a.button(hdc, gearBtn, "设置", "settings", 0, "ghost")

	// 当前播放卡片
	card := RECT{p, a.S(48), w - p, a.S(48) + a.S(174)}
	a.round(hdc, card, 14, cPanel)
	cur := a.st.Current
	coverSize := a.S(100)
	cover := RECT{card.Left + a.S(14), card.Top + a.S(14), card.Left + a.S(14) + coverSize, card.Top + a.S(14) + coverSize}
	if cur != nil && cur.CoverURL != nil {
		a.drawCover(hdc, cover, *cur.CoverURL, 10)
	} else {
		a.drawCover(hdc, cover, "", 10)
	}
	rx := cover.Right + a.S(14)
	right := RECT{rx, card.Top, card.Right - a.S(14), card.Bottom}
	title := "等你点歌"
	artist := "搜索歌名或粘贴 B 站链接"
	sub := "空闲"
	if cur != nil {
		title = cur.Title
		artist = dashIfEmpty(ptrStr(cur.Artist))
		sub = sourceLabel(cur.Source)
		if cur.DurationMs != nil {
			sub += " · " + fmtTime(*cur.DurationMs)
		}
		if a.st.Revision > 0 && a.wsStatus == "online" {
			sub += " · " + map[bool]string{true: "已暂停", false: "播放中"}[a.st.Paused]
		}
		if lyr := a.currentLyric(); lyr != "" {
			sub = "♪ " + lyr
		}
	}
	a.text(hdc, title, RECT{right.Left, card.Top + a.S(14), right.Right, card.Top + a.S(40)}, "title", cText, dtSingleLine|dtVCenter|dtLeft|dtEndEllipsis)
	a.text(hdc, artist, RECT{right.Left, card.Top + a.S(42), right.Right, card.Top + a.S(62)}, "text", cDim, dtSingleLine|dtVCenter|dtLeft|dtEndEllipsis)
	a.text(hdc, sub, RECT{right.Left, card.Top + a.S(64), right.Right, card.Top + a.S(80)}, "small", cFaint, dtSingleLine|dtVCenter|dtLeft|dtEndEllipsis)

	// 控制行
	ctlY := card.Top + a.S(86)
	playR := RECT{right.Left, ctlY, right.Left + a.S(42), ctlY + a.S(42)}
	glyph := iconPlay
	accentPlay := true
	if cur != nil && !a.st.Paused {
		glyph = iconPause
	}
	a.iconButton(hdc, playR, glyph, "play", 0, accentPlay)
	skipR := RECT{playR.Right + a.S(8), ctlY + a.S(4), playR.Right + a.S(8) + a.S(34), ctlY + a.S(38)}
	a.iconButton(hdc, skipR, iconNext, "skip", 0, false)

	// 音量（右上区域剩余空间）
	volX := skipR.Right + a.S(14)
	volRight := right.Right
	if volRight-volX > a.S(96) {
		a.icon(hdc, iconVol, volX+a.S(8), ctlY+a.S(21), "iconSm", cDim)
		volTrack := RECT{volX + a.S(20), ctlY + a.S(19), volRight - a.S(40), ctlY + a.S(23)}
		volPct := a.st.Volume
		if a.dragVol >= 0 {
			volPct = a.dragVol
		}
		if volPct < 0 {
			volPct = 0
		}
		if volPct > 100 {
			volPct = 100
		}
		a.bar(hdc, volTrack, float64(volPct)/100.0, a.dragKind == "vol")
		a.volRect = RECT{volTrack.Left, volTrack.Top - a.S(12), volTrack.Right, volTrack.Bottom + a.S(12)}
		a.text(hdc, fmt.Sprintf("%d%%", volPct), RECT{volRight - a.S(36), ctlY, volRight, ctlY + a.S(42)}, "small", cDim, dtSingleLine|dtVCenter|dtRight)
	}

	// 进度条（卡片底部）
	barY := card.Bottom - a.S(38)
	seekTrack := RECT{card.Left + a.S(14), barY, card.Right - a.S(14), barY + a.S(6)}
	pos := a.positionMs()
	var dur int64
	if cur != nil && cur.DurationMs != nil {
		dur = *cur.DurationMs
	}
	shown := pos
	if a.dragPreview >= 0 {
		shown = a.dragPreview
	}
	pct := 0.0
	if dur > 0 {
		pct = float64(shown) / float64(dur)
	}
	a.bar(hdc, seekTrack, pct, a.dragKind == "seek")
	a.seekRect = RECT{seekTrack.Left, seekTrack.Top - a.S(10), seekTrack.Right, seekTrack.Bottom + a.S(10)}
	a.progressRect = RECT{seekTrack.Left, seekTrack.Top - a.S(14), seekTrack.Right, card.Bottom}
	timeY := barY + a.S(12)
	a.text(hdc, fmtTime(shown), RECT{seekTrack.Left, timeY, seekTrack.Left + a.S(60), timeY + a.S(16)}, "small", cDim, dtSingleLine|dtVCenter|dtLeft)
	durTxt := "-:--"
	if dur > 0 {
		durTxt = fmtTime(dur)
	}
	a.text(hdc, durTxt, RECT{seekTrack.Right - a.S(60), timeY, seekTrack.Right, timeY + a.S(16)}, "small", cDim, dtSingleLine|dtVCenter|dtRight)

	// 搜索框行
	rowY := card.Bottom + a.S(12)
	rowH := a.S(40)
	searchRow := RECT{p, rowY, w - p, rowY + rowH}
	goBtnW := a.S(64)
	goR := RECT{searchRow.Right - goBtnW, rowY, searchRow.Right, rowY + rowH}
	editOuter := RECT{searchRow.Left, rowY, goR.Left - a.S(8), rowY + rowH}
	a.round(hdc, editOuter, 10, cPanel2)
	a.roundStroke(hdc, editOuter, 10, cBorder, 1)
	a.button(hdc, goR, "搜索", "search_btn", 0, "primary")
	editInner := RECT{editOuter.Left + a.S(12), editOuter.Top + a.S(10), editOuter.Right - a.S(10), editOuter.Bottom - a.S(10)}
	a.syncEdit(editInner, true, "搜歌 / 歌手 / 粘贴 B 站链接", "search")

	// Tab 行
	tabY := searchRow.Bottom + a.S(10)
	tabH := a.S(30)
	searchTab := RECT{p, tabY, p + a.S(82), tabY + tabH}
	queueTab := RECT{searchTab.Right + a.S(6), tabY, searchTab.Right + a.S(6) + a.S(92), tabY + tabH}
	a.tabButton(hdc, searchTab, "搜索结果", a.tab == "search", 0)
	a.tabButton(hdc, queueTab, fmt.Sprintf("队列 %d", len(a.st.Queue)), a.tab == "queue", 1)
	if a.searching {
		a.text(hdc, "搜索中…", RECT{queueTab.Right + a.S(8), tabY, w - p, tabY + tabH}, "small", cDim, dtSingleLine|dtVCenter|dtRight)
	}

	// 列表区
	listTop := tabY + tabH + a.S(8)
	a.listRect = RECT{p, listTop, w - p, h - p}
	a.paintList(hdc, a.listRect)

	// Toast
	a.paintToast(hdc, w, h)
}

func (a *App) tabButton(hdc uintptr, r RECT, label string, active bool, idx int) {
	color := uint32(cDim)
	font := "text"
	if active {
		color = cText
		font = "bold"
	}
	a.text(hdc, label, r, font, color, dtSingleLine|dtVCenter|dtLeft)
	if active {
		a.round(hdc, RECT{r.Left, r.Bottom - a.S(3), r.Left + a.S(30), r.Bottom}, 2, cAccent)
	}
	a.addHit(r, "tab", idx)
}

func (a *App) paintList(hdc uintptr, lr RECT) {
	if lr.Bottom <= lr.Top {
		return
	}
	if a.tab == "queue" || a.results == nil {
		a.paintQueueList(hdc, lr)
		return
	}
	if a.resultsErr != "" && len(a.results) == 0 {
		a.text(hdc, a.resultsErr, RECT{lr.Left, lr.Top + a.S(24), lr.Right, lr.Top + a.S(52)}, "text", cDim, dtSingleLine|dtVCenter|dtCenter|dtEndEllipsis)
		return
	}
	if len(a.results) == 0 {
		if a.searching {
			a.text(hdc, "正在搜索…", RECT{lr.Left, lr.Top + a.S(24), lr.Right, lr.Top + a.S(52)}, "text", cDim, dtSingleLine|dtVCenter|dtCenter)
		} else {
			a.text(hdc, "搜歌名 / 歌手，或粘贴 B 站链接 / BV 号", RECT{lr.Left, lr.Top + a.S(40), lr.Right, lr.Top + a.S(66)}, "text", cDim, dtSingleLine|dtVCenter|dtCenter|dtEndEllipsis)
		}
		return
	}

	rowH := a.S(58)
	contentH := int32(len(a.results)) * rowH
	maxScroll := contentH - (lr.Bottom - lr.Top)
	if maxScroll < 0 {
		maxScroll = 0
	}
	if int32(a.scroll) > maxScroll {
		a.scroll = int(maxScroll)
	}
	if a.scroll < 0 {
		a.scroll = 0
	}
	saved, _, _ := pSaveDC.Call(hdc)
	clipRgn, _, _ := pCreateRectRgn.Call(uintptr(lr.Left), uintptr(lr.Top), uintptr(lr.Right), uintptr(lr.Bottom))
	pSelectClipRgn.Call(hdc, clipRgn)
	first := int(int32(a.scroll) / rowH)
	for i := first; i < len(a.results); i++ {
		y := lr.Top + int32(i)*rowH - int32(a.scroll)
		if y > lr.Bottom {
			break
		}
		if y+rowH < lr.Top {
			continue
		}
		it := a.results[i]
		row := RECT{lr.Left, y, lr.Right, y + rowH - a.S(4)}
		a.addHit(row, "row", i)
		rowBg := uint32(cPanel)
		if a.isHover("row", i) {
			rowBg = cPanel2
		}
		a.round(hdc, row, 10, rowBg)
		thumb := a.S(42)
		tr := RECT{row.Left + a.S(8), row.Top + (row.Bottom-row.Top-thumb)/2, row.Left + a.S(8) + thumb, row.Top + (row.Bottom-row.Top-thumb)/2 + thumb}
		if it.CoverURL != nil && *it.CoverURL != "" {
			a.ensureCover(*it.CoverURL)
			a.drawCover(hdc, tr, *it.CoverURL, 8)
		} else {
			a.drawCover(hdc, tr, "", 8)
		}
		btnW := a.S(52)
		btnR := RECT{row.Right - a.S(8) - btnW, row.Top + (row.Bottom-row.Top-a.S(30))/2, row.Right - a.S(8), row.Top + (row.Bottom-row.Top-a.S(30))/2 + a.S(30)}
		nextW := a.S(44)
		nextR := RECT{btnR.Left - a.S(4) - nextW, btnR.Top, btnR.Left - a.S(4), btnR.Bottom}
		favW := a.S(32)
		favR := RECT{nextR.Left - a.S(4) - favW, btnR.Top, nextR.Left - a.S(4), btnR.Bottom}
		tx := tr.Right + a.S(10)
		tArea := RECT{tx, row.Top + a.S(7), favR.Left - a.S(6), row.Bottom - a.S(6)}
		a.text(hdc, it.Title, RECT{tArea.Left, tArea.Top, tArea.Right, tArea.Top + a.S(20)}, "bold", cText, dtSingleLine|dtVCenter|dtLeft|dtEndEllipsis)
		line2 := sourceLabel(it.Source)
		if it.VIP {
			line2 += " · VIP"
		}
		if it.Artist != nil && *it.Artist != "" {
			line2 += " · " + *it.Artist
		}
		if it.DurationMs != nil && *it.DurationMs > 0 {
			line2 += " · " + fmtTime(*it.DurationMs)
		}
		a.text(hdc, line2, RECT{tArea.Left, tArea.Top + a.S(22), tArea.Right, tArea.Top + a.S(40)}, "small", cDim, dtSingleLine|dtVCenter|dtLeft|dtEndEllipsis)
		a.button(hdc, favR, "藏", fmt.Sprintf("result_fav:%d", i), i, "ghost")
		if it.VIP {
			a.buttonDisabled(hdc, btnR, "需会员")
		} else {
			a.button(hdc, nextR, "下首", fmt.Sprintf("result_next:%d", i), i, "ghost")
			a.button(hdc, btnR, "点歌", fmt.Sprintf("result_add:%d", i), i, "primary")
		}
	}
	pSelectClipRgn.Call(hdc, 0)
	pDeleteObject.Call(clipRgn)
	pRestoreDC.Call(hdc, saved)

	// 细滚动条
	if maxScroll > 0 {
		trackTop := lr.Top
		trackH := lr.Bottom - lr.Top
		thumbH := trackH * trackH / (trackH + maxScroll)
		if thumbH < a.S(24) {
			thumbH = a.S(24)
		}
		thumbY := trackTop + (trackH-thumbH)*int32(a.scroll)/maxScroll
		barR := RECT{lr.Right - a.S(3), thumbY, lr.Right, thumbY + thumbH}
		a.round(hdc, barR, 2, cBorder)
	}
}

func (a *App) buttonDisabled(hdc uintptr, r RECT, label string) {
	a.round(hdc, r, 8, cPanel2)
	a.text(hdc, label, r, "bold", cFaint, dtSingleLine|dtVCenter|dtCenter)
}

func (a *App) paintQueueList(hdc uintptr, lr RECT) {
	q := a.st.Queue
	if len(q) == 0 {
		msg := "队列空空的，搜首歌吧"
		a.text(hdc, msg, RECT{lr.Left, lr.Top + a.S(40), lr.Right, lr.Top + a.S(66)}, "text", cDim, dtSingleLine|dtVCenter|dtCenter)
		return
	}
	rowH := a.S(58)
	contentH := int32(len(q)) * rowH
	maxScroll := contentH - (lr.Bottom - lr.Top)
	if maxScroll < 0 {
		maxScroll = 0
	}
	if int32(a.scroll) > maxScroll {
		a.scroll = int(maxScroll)
	}
	if a.scroll < 0 {
		a.scroll = 0
	}
	saved, _, _ := pSaveDC.Call(hdc)
	clipRgn, _, _ := pCreateRectRgn.Call(uintptr(lr.Left), uintptr(lr.Top), uintptr(lr.Right), uintptr(lr.Bottom))
	pSelectClipRgn.Call(hdc, clipRgn)
	for i := 0; i < len(q); i++ {
		y := lr.Top + int32(i)*rowH - int32(a.scroll)
		if y > lr.Bottom {
			break
		}
		if y+rowH < lr.Top {
			continue
		}
		it := q[i]
		row := RECT{lr.Left, y, lr.Right, y + rowH - a.S(4)}
		a.addHit(row, "row", i)
		rowBg := uint32(cPanel)
		if a.isHover("row", i) {
			rowBg = cPanel2
		}
		a.round(hdc, row, 10, rowBg)
		a.text(hdc, fmt.Sprintf("%02d", i+1), RECT{row.Left + a.S(8), row.Top, row.Left + a.S(36), row.Bottom}, "small", cFaint, dtSingleLine|dtVCenter|dtCenter)
		btnW := a.S(46)
		btnR := RECT{row.Right - a.S(8) - btnW, row.Top + (row.Bottom-row.Top-a.S(28))/2, row.Right - a.S(8), row.Top + (row.Bottom-row.Top-a.S(28))/2 + a.S(28)}
		topW := a.S(38)
		topR := RECT{btnR.Left - a.S(4) - topW, btnR.Top, btnR.Left - a.S(4), btnR.Bottom}
		tx := row.Left + a.S(40)
		titleTxt := it.Title
		if it.Count > 1 {
			titleTxt = fmt.Sprintf("%s  ×%d", it.Title, it.Count)
		}
		a.text(hdc, titleTxt, RECT{tx, row.Top + a.S(7), topR.Left - a.S(8), row.Top + a.S(27)}, "bold", cText, dtSingleLine|dtVCenter|dtLeft|dtEndEllipsis)
		line2 := sourceLabel(it.Source)
		if it.Artist != nil && *it.Artist != "" {
			line2 += " · " + *it.Artist
		}
		if it.DurationMs != nil && *it.DurationMs > 0 {
			line2 += " · " + fmtTime(*it.DurationMs)
		}
		if it.RequestedBy != "" {
			line2 += " · " + it.RequestedBy
		}
		a.text(hdc, line2, RECT{tx, row.Top + a.S(28), topR.Left - a.S(8), row.Top + a.S(46)}, "small", cDim, dtSingleLine|dtVCenter|dtLeft|dtEndEllipsis)
		a.button(hdc, topR, "顶", fmt.Sprintf("queue_top:%d", i), i, "ghost")
		a.button(hdc, btnR, "移除", fmt.Sprintf("queue_remove:%d", i), i, "ghost")
	}
	pSelectClipRgn.Call(hdc, 0)
	pDeleteObject.Call(clipRgn)
	pRestoreDC.Call(hdc, saved)
	if maxScroll > 0 {
		trackH := lr.Bottom - lr.Top
		thumbH := trackH * trackH / (trackH + maxScroll)
		if thumbH < a.S(24) {
			thumbH = a.S(24)
		}
		thumbY := lr.Top + (trackH-thumbH)*int32(a.scroll)/maxScroll
		a.round(hdc, RECT{lr.Right - a.S(3), thumbY, lr.Right, thumbY + thumbH}, 2, cBorder)
	}
}

func (a *App) paintToast(hdc uintptr, w, h int32) {
	if a.toastText == "" || time.Now().After(a.toastUntil) {
		return
	}
	tw := int32(math.Min(float64(w-a.S(48)), float64(w)))
	// 用实际文字宽度估算，最多两行裁切
	tr := RECT{a.S(24), h - a.S(48), w - a.S(24), h - a.S(16)}
	a.round(hdc, tr, 10, cPanel3)
	a.roundStroke(hdc, tr, 10, cBorder, 1)
	a.text(hdc, a.toastText, RECT{tr.Left + a.S(12), tr.Top, tr.Right - a.S(12), tr.Bottom}, "small", cText, dtSingleLine|dtVCenter|dtCenter|dtEndEllipsis)
	_ = tw
}

// 超小停靠图标：封面铺满 + 底部细进度 + 状态小点
func (a *App) paintDock(hdc uintptr, w, h int32) {
	a.seekRect = RECT{}
	a.volRect = RECT{}
	cur := a.st.Current
	url := ""
	if cur != nil && cur.CoverURL != nil {
		url = *cur.CoverURL
	}
	if url != "" {
		a.ensureCover(url)
	}
	a.fill(hdc, RECT{0, 0, w, h}, cPanel3)
	// 圆形/圆角裁切由窗口 region 完成，这里直接铺满
	if url != "" {
		a.drawCover(hdc, RECT{0, 0, w, h}, url, 0)
	} else {
		a.fill(hdc, RECT{0, 0, w, h}, cPanel2)
		a.icon(hdc, "\uE8D6", w/2, h/2-a.S(3), "iconLg", cAccent)
	}
	// 底部进度条
	dur := int64(0)
	if cur != nil && cur.DurationMs != nil {
		dur = *cur.DurationMs
	}
	pct := 0.0
	if dur > 0 {
		pct = float64(a.positionMs()) / float64(dur)
	}
	barBg := RECT{0, h - a.S(5), w, h}
	fillRectColor(hdc, barBg, colorHex(0x0b1117))
	if pct > 0 {
		if pct > 1 {
			pct = 1
		}
		fillRectColor(hdc, RECT{0, h - a.S(5), int32(float64(w) * pct), h}, colorHex(cAccent))
	}
	// 播放状态小点（右上）
	dot := RECT{}
	dotColor := uint32(cWarn)
	if cur != nil && !a.st.Paused && a.wsStatus == "online" {
		dotColor = cAccent
	} else if cur == nil {
		dotColor = cFaint
	}
	_ = dot
	fillCircle(hdc, w-a.S(9), a.S(9), a.S(4), colorHex(0x0b1117))
	fillCircle(hdc, w-a.S(9), a.S(9), a.S(2), colorHex(dotColor))
	a.progressRect = RECT{0, h - a.S(10), w, h}
	a.syncEdit(RECT{}, false, "", a.editMode)
}

func (a *App) paintCompact(hdc uintptr, w, h int32) {
	p := a.S(8)
	a.seekRect = RECT{}
	a.volRect = RECT{}
	cur := a.st.Current

	// 封面 42dp
	cover := a.S(42)
	top := (h - a.S(5) - cover) / 2
	if top < a.S(2) {
		top = a.S(2)
	}
	coverR := RECT{p, top, p + cover, top + cover}
	url := ""
	if cur != nil && cur.CoverURL != nil {
		url = *cur.CoverURL
		a.ensureCover(url)
	}
	if url != "" {
		a.drawCover(hdc, coverR, url, 9)
	} else {
		a.drawCover(hdc, coverR, "", 9)
	}

	// 右侧：下一首 / 播放·暂停 / 展开主窗口
	cy := (h - a.S(5)) / 2
	expSize := a.S(22)
	expandR := RECT{w - p - expSize, cy - expSize/2, w - p, cy + expSize/2}
	playSize := a.S(32)
	playR := RECT{expandR.Left - a.S(4) - playSize, cy - playSize/2, expandR.Left - a.S(4), cy + playSize/2}
	nextSize := a.S(26)
	nextR := RECT{playR.Left - a.S(2) - nextSize, cy - nextSize/2, playR.Left - a.S(2), cy + nextSize/2}
	a.iconButton(hdc, playR, map[bool]string{true: iconPlay, false: iconPause}[cur == nil || a.st.Paused], "play", 0, true)
	a.iconButton(hdc, nextR, iconNext, "skip", 0, false)
	a.iconButton(hdc, expandR, iconExpand, "expand", 0, false)

	// 文本（两行）
	title := "等你点歌"
	line2 := "右键：设置 · 隐藏"
	if cur != nil {
		title = cur.Title
		line2 = sourceLabel(cur.Source)
		if ar := ptrStr(cur.Artist); ar != "" {
			line2 = ar + " · " + line2
		}
		if a.st.Paused {
			line2 += " · 已暂停"
		} else if a.wsStatus != "online" {
			line2 += " · 重连中"
		}
	} else if a.wsStatus != "online" {
		line2 = "连接中…"
	}
	if a.toastText != "" && time.Now().Before(a.toastUntil) {
		line2 = a.toastText
	} else if time.Now().Before(a.volFlashUntil) {
		line2 = fmt.Sprintf("音量 %d%%", a.volFlash)
	} else if cur != nil {
		if lyr := a.currentLyric(); lyr != "" {
			line2 = "♪ " + lyr
		}
	}
	tx := coverR.Right + a.S(8)
	textRight := nextR.Left - a.S(6)
	a.text(hdc, title, RECT{tx, coverR.Top + a.S(1), textRight, coverR.Top + a.S(21)}, "bold", cText, dtSingleLine|dtVCenter|dtLeft|dtEndEllipsis)
	a.text(hdc, line2, RECT{tx, coverR.Top + a.S(22), textRight, coverR.Bottom}, "small", cDim, dtSingleLine|dtVCenter|dtLeft|dtEndEllipsis)

	// 底部细进度条（可点/拖）
	barR := RECT{p, h - a.S(4), w - p, h - a.S(1)}
	pos := a.positionMs()
	shown := pos
	if a.dragPreview >= 0 {
		shown = a.dragPreview
	}
	dur := int64(0)
	if cur != nil && cur.DurationMs != nil {
		dur = *cur.DurationMs
	}
	pct := 0.0
	if dur > 0 {
		pct = float64(shown) / float64(dur)
	}
	a.bar(hdc, barR, pct, a.dragKind == "seek")
	a.seekRect = RECT{barR.Left, h - a.S(12), barR.Right, h}
	a.progressRect = RECT{barR.Left, h - a.S(8), barR.Right, h}
	a.syncEdit(RECT{}, false, "", a.editMode)
}

func (a *App) paintShare(hdc uintptr, w, h int32) {
	p := a.S(28)
	y := a.S(26)
	a.text(hdc, "手机扫码遥控", RECT{p, y, w - p, y + a.S(34)}, "title", cText, dtSingleLine|dtVCenter|dtLeft)
	a.text(hdc, "微信扫一扫或手机相机扫码打开点歌台", RECT{p, y + a.S(38), w - p, y + a.S(60)}, "small", cDim, dtSingleLine|dtVCenter|dtLeft)
	qr := a.S(280)
	qrR := RECT{w/2 - qr/2, y + a.S(78), w/2 + qr/2, y + a.S(78) + qr}
	if a.shareBusy {
		a.round(hdc, qrR, 14, cPanel2)
		a.text(hdc, "二维码生成中…", qrR, "text", cDim, dtSingleLine|dtVCenter|dtCenter)
	} else if a.shareErr != "" {
		a.round(hdc, qrR, 14, cPanel2)
		a.text(hdc, a.shareErr, qrR, "text", cDanger, dtSingleLine|dtVCenter|dtCenter)
	} else if a.shareURL != "" {
		a.round(hdc, qrR, 14, 0xFFFFFFFF)
		inner := RECT{qrR.Left + a.S(10), qrR.Top + a.S(10), qrR.Right - a.S(10), qrR.Bottom - a.S(10)}
		a.drawCover(hdc, inner, "share://qr", 8)
	} else {
		a.round(hdc, qrR, 14, cPanel2)
		a.text(hdc, "点下方刷新生成二维码", qrR, "small", cDim, dtSingleLine|dtVCenter|dtCenter)
	}
	urlY := y + a.S(78) + qr + a.S(12)
	a.round(hdc, RECT{p, urlY, w - p, urlY + a.S(38)}, 10, cPanel2)
	a.text(hdc, dashIfEmpty(a.shareURL), RECT{p + a.S(10), urlY, w - p - a.S(10), urlY + a.S(38)}, "small", cAccent, dtSingleLine|dtVCenter|dtLeft|dtEndEllipsis)
	expTxt := "有效期 24 小时；微信若拦截请点右上角在浏览器打开"
	if a.shareExpires > 0 {
		t := time.UnixMilli(a.shareExpires)
		expTxt = "有效期至 " + t.Format("01-02 15:04") + " · 微信被拦截时请用浏览器打开"
	}
	a.text(hdc, expTxt, RECT{p, urlY + a.S(46), w - p, urlY + a.S(68)}, "small", cFaint, dtSingleLine|dtVCenter|dtLeft|dtEndEllipsis)
	btnY := h - a.S(72)
	half := (w - p*2 - a.S(10)) / 2
	refreshR := RECT{p, btnY, p + half, btnY + a.S(42)}
	closeR := RECT{refreshR.Right + a.S(10), btnY, w - p, btnY + a.S(42)}
	a.button(hdc, refreshR, "刷新二维码", "share_refresh", 0, "border")
	a.button(hdc, closeR, "关闭", "share_close", 0, "ghost")
	a.text(hdc, "Esc 也可关闭 · 二维码约 1 分钟内有效生成后可随时刷新", RECT{p, btnY - a.S(24), w - p, btnY - a.S(4)}, "small", cFaint, dtSingleLine|dtVCenter|dtLeft)
	a.syncEdit(RECT{}, false, "", a.editMode)
}

func (a *App) paintOnboarding(hdc uintptr, w, h int32) {
	p := a.S(28)
	y := a.S(64)
	a.text(hdc, "蟹Bro · KOOK Music", RECT{p, y, w - p, y + a.S(34)}, "h1", cText, dtSingleLine|dtVCenter|dtLeft)
	a.text(hdc, "朋友一起听歌 · 填一次服务器地址即可", RECT{p, y + a.S(40), w - p, y + a.S(60)}, "text", cDim, dtSingleLine|dtVCenter|dtLeft)

	formY := y + a.S(88)
	if a.stage == "token" {
		a.text(hdc, "服务器："+a.pendingServer, RECT{p, formY, w - p, formY + a.S(22)}, "small", cDim, dtSingleLine|dtVCenter|dtLeft|dtEndEllipsis)
		a.text(hdc, "该服务器开启了访问口令", RECT{p, formY + a.S(28), w - p, formY + a.S(50)}, "bold", cText, dtSingleLine|dtVCenter|dtLeft)
	} else {
		a.text(hdc, "服务器地址（或邀请链接）", RECT{p, formY, w - p, formY + a.S(22)}, "bold", cText, dtSingleLine|dtVCenter|dtLeft)
	}
	outer := RECT{p, formY + a.S(62), w - p, formY + a.S(62) + a.S(48)}
	a.round(hdc, outer, 10, cPanel2)
	a.roundStroke(hdc, outer, 10, cAccent, 1)
	inner := RECT{outer.Left + a.S(12), outer.Top + a.S(12), outer.Right - a.S(12), outer.Bottom - a.S(12)}
	cue := "例如 https://music.example.com"
	if a.stage == "token" {
		cue = "输入访问口令"
	}
	a.syncEdit(inner, true, cue, a.stage)

	errText := a.onboardErr
	if errText == "" && a.stage == "server" {
		errText = "例如 https://music.example.com（填好一次，以后不再询问）"
	}
	errColor := uint32(cDim)
	if a.onboardErr != "" {
		errColor = cDanger
	}
	a.text(hdc, errText, RECT{p, outer.Bottom + a.S(10), w - p, outer.Bottom + a.S(44)}, "small", errColor, dtSingleLine|dtVCenter|dtLeft|dtEndEllipsis)

	btnY := outer.Bottom + a.S(56)
	label := "连接并开始"
	if a.onboardBusy {
		label = "连接中…"
	}
	connectR := RECT{p, btnY, w - p, btnY + a.S(46)}
	a.button(hdc, connectR, label, "onboard_connect", 0, "primary")

	if a.onboardCancel {
		cancelR := RECT{p, connectR.Bottom + a.S(10), w - p, connectR.Bottom + a.S(10) + a.S(40)}
		a.button(hdc, cancelR, "取消", "onboard_cancel", 0, "ghost")
	} else {
		a.text(hdc, "填错随时可在右上角「设置」里更换", RECT{p, connectR.Bottom + a.S(14), w - p, connectR.Bottom + a.S(36)}, "small", cFaint, dtSingleLine|dtVCenter|dtLeft)
	}
	a.paintToast(hdc, w, h)
}

func (a *App) paintSettings(hdc uintptr, w, h int32) {
	p := a.S(18)
	y := a.S(16)
	a.text(hdc, "设置", RECT{p, y, w - p, y + a.S(34)}, "title", cText, dtSingleLine|dtVCenter|dtLeft)
	a.round(hdc, RECT{p, y + a.S(44), w - p, y + a.S(45)}, 1, cBorder)

	rowY := y + a.S(58)
	rowH := a.S(58)
	// 服务器
	rowR := RECT{p, rowY, w - p, rowY + rowH - a.S(8)}
	a.round(hdc, rowR, 10, cPanel)
	a.text(hdc, "服务器", RECT{rowR.Left + a.S(12), rowR.Top + a.S(8), rowR.Right, rowR.Top + a.S(26)}, "bold", cText, dtSingleLine|dtVCenter|dtLeft)
	a.text(hdc, dashIfEmpty(a.cfg.Server), RECT{rowR.Left + a.S(12), rowR.Top + a.S(28), rowR.Right - a.S(78), rowR.Bottom - a.S(6)}, "small", cDim, dtSingleLine|dtVCenter|dtLeft|dtEndEllipsis)
	bR := RECT{rowR.Right - a.S(68), rowR.Top + a.S(13), rowR.Right - a.S(8), rowR.Bottom - a.S(13)}
	a.button(hdc, bR, "更换", "settings_server", 0, "border")

	rowY += rowH
	rowR = RECT{p, rowY, w - p, rowY + rowH - a.S(8)}
	a.round(hdc, rowR, 10, cPanel)
	a.text(hdc, "访问口令", RECT{rowR.Left + a.S(12), rowR.Top + a.S(8), rowR.Right, rowR.Top + a.S(26)}, "bold", cText, dtSingleLine|dtVCenter|dtLeft)
	state := "未设置"
	if a.cfg.Token != "" {
		state = "已设置"
	}
	a.text(hdc, state, RECT{rowR.Left + a.S(12), rowR.Top + a.S(28), rowR.Right - a.S(86), rowR.Bottom - a.S(6)}, "small", cDim, dtSingleLine|dtVCenter|dtLeft)
	bR = RECT{rowR.Right - a.S(78), rowR.Top + a.S(13), rowR.Right - a.S(8), rowR.Bottom - a.S(13)}
	a.button(hdc, bR, "重设", "settings_token", 0, "border")

	rowY += rowH
	rowR = RECT{p, rowY, w - p, rowY + rowH - a.S(8)}
	a.round(hdc, rowR, 10, cPanel)
	a.text(hdc, "关闭按钮收起到托盘", RECT{rowR.Left + a.S(12), rowR.Top, rowR.Right - a.S(78), rowR.Bottom}, "text", cText, dtSingleLine|dtVCenter|dtLeft)
	yes := a.cfg.closeToTray()
	lab := "已开启"
	if !yes {
		lab = "已关闭"
	}
	bR = RECT{rowR.Right - a.S(78), rowR.Top + a.S(13), rowR.Right - a.S(8), rowR.Bottom - a.S(13)}
	a.button(hdc, bR, lab, "settings_tray", 0, "border")

	rowY += rowH
	rowR = RECT{p, rowY, w - p, rowY + rowH - a.S(8)}
	a.round(hdc, rowR, 10, cPanel)
	a.text(hdc, "全局快捷键", RECT{rowR.Left + a.S(12), rowR.Top + a.S(6), rowR.Right - a.S(78), rowR.Top + a.S(26)}, "text", cText, dtSingleLine|dtVCenter|dtLeft)
	a.text(hdc, "Ctrl+Alt+M 迷你 · Ctrl+Alt+空格 播放/暂停", RECT{rowR.Left + a.S(12), rowR.Top + a.S(26), rowR.Right - a.S(78), rowR.Bottom - a.S(4)}, "small", cDim, dtSingleLine|dtVCenter|dtLeft|dtEndEllipsis)
	lab = "已关闭"
	if a.cfg.hotkeysEnabled() {
		lab = "已开启"
	}
	bR = RECT{rowR.Right - a.S(78), rowR.Top + a.S(13), rowR.Right - a.S(8), rowR.Bottom - a.S(13)}
	a.button(hdc, bR, lab, "settings_hotkey", 0, "border")

	rowY += rowH
	rowR = RECT{p, rowY, w - p, rowY + rowH - a.S(8)}
	a.round(hdc, rowR, 10, cPanel)
	a.text(hdc, "媒体键控制", RECT{rowR.Left + a.S(12), rowR.Top + a.S(6), rowR.Right - a.S(78), rowR.Top + a.S(26)}, "text", cText, dtSingleLine|dtVCenter|dtLeft)
	a.text(hdc, "键盘播放/上一首/下一首（可能占用其他播放器）", RECT{rowR.Left + a.S(12), rowR.Top + a.S(26), rowR.Right - a.S(78), rowR.Bottom - a.S(4)}, "small", cDim, dtSingleLine|dtVCenter|dtLeft|dtEndEllipsis)
	lab = "已关闭"
	if a.cfg.mediaKeysEnabled() {
		lab = "已开启"
	}
	bR = RECT{rowR.Right - a.S(78), rowR.Top + a.S(13), rowR.Right - a.S(8), rowR.Bottom - a.S(13)}
	a.button(hdc, bR, lab, "settings_mediakeys", 0, "border")

	rowY += rowH
	rowR = RECT{p, rowY, w - p, rowY + rowH - a.S(8)}
	a.round(hdc, rowR, 10, cPanel)
	a.text(hdc, "开机自动启动", RECT{rowR.Left + a.S(12), rowR.Top, rowR.Right - a.S(78), rowR.Bottom}, "text", cText, dtSingleLine|dtVCenter|dtLeft)
	lab = "已关闭"
	if a.autoStart {
		lab = "已开启"
	}
	bR = RECT{rowR.Right - a.S(78), rowR.Top + a.S(13), rowR.Right - a.S(8), rowR.Bottom - a.S(13)}
	a.button(hdc, bR, lab, "settings_autostart", 0, "border")

	rowY += rowH
	rowR = RECT{p, rowY, w - p, rowY + rowH - a.S(8)}
	a.round(hdc, rowR, 10, cPanel)
	a.text(hdc, "音乐账号（网易云 / QQ 音乐）", RECT{rowR.Left + a.S(12), rowR.Top + a.S(6), rowR.Right - a.S(98), rowR.Top + a.S(26)}, "text", cText, dtSingleLine|dtVCenter|dtLeft|dtEndEllipsis)
	a.text(hdc, "扫码 / Cookie 在网页端管理", RECT{rowR.Left + a.S(12), rowR.Top + a.S(26), rowR.Right - a.S(98), rowR.Bottom - a.S(4)}, "small", cDim, dtSingleLine|dtVCenter|dtLeft)
	bR = RECT{rowR.Right - a.S(88), rowR.Top + a.S(13), rowR.Right - a.S(8), rowR.Bottom - a.S(13)}
	a.button(hdc, bR, "网页版", "settings_web", 0, "border")

	// 音效（桌面精简：预设循环 + 响度开关）
	rowY += rowH
	rowR = RECT{p, rowY, w - p, rowY + rowH - a.S(8)}
	a.round(hdc, rowR, 10, cPanel)
	a.text(hdc, "音效预设", RECT{rowR.Left + a.S(12), rowR.Top + a.S(6), rowR.Right - a.S(98), rowR.Top + a.S(26)}, "text", cText, dtSingleLine|dtVCenter|dtLeft)
	a.text(hdc, "均衡器 / 低音增强（完整设置请用网页端）", RECT{rowR.Left + a.S(12), rowR.Top + a.S(26), rowR.Right - a.S(98), rowR.Bottom - a.S(4)}, "small", cDim, dtSingleLine|dtVCenter|dtLeft|dtEndEllipsis)
	bR = RECT{rowR.Right - a.S(88), rowR.Top + a.S(13), rowR.Right - a.S(8), rowR.Bottom - a.S(13)}
	a.button(hdc, bR, a.audioPresetName(), "settings_audio_cycle", 0, "border")

	rowY += rowH
	rowR = RECT{p, rowY, w - p, rowY + rowH - a.S(8)}
	a.round(hdc, rowR, 10, cPanel)
	a.text(hdc, "响度归一化", RECT{rowR.Left + a.S(12), rowR.Top, rowR.Right - a.S(78), rowR.Bottom}, "text", cText, dtSingleLine|dtVCenter|dtLeft)
	lab = "已关闭"
	if a.audioNormalize {
		lab = "已开启"
	}
	bR = RECT{rowR.Right - a.S(78), rowR.Top + a.S(13), rowR.Right - a.S(8), rowR.Bottom - a.S(13)}
	a.button(hdc, bR, lab, "settings_audio_norm", 0, "border")

	// 底部
	closeR := RECT{p, h - a.S(56), w - p, h - a.S(16)}
	a.button(hdc, closeR, "关闭", "settings_close", 0, "ghost")
	a.text(hdc, "CrabBro Native v"+appVersion+" · 原生单窗口 · 不加载网页内核", RECT{p, closeR.Top - a.S(26), w - p, closeR.Top - a.S(6)}, "small", cFaint, dtSingleLine|dtVCenter|dtLeft|dtEndEllipsis)
	// 设置页不显示编辑框
	a.syncEdit(RECT{}, false, "", a.editMode)
}
