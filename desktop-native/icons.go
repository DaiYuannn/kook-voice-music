//go:build windows

package main

import (
	"syscall"
	"unsafe"
)

var pCreateIconFromResourceEx = user32.NewProc("CreateIconFromResourceEx")

type iconCanvas struct {
	w, h int
	px   []byte // RGBA straight alpha, top-down
}

func newCanvas(w, h int) *iconCanvas {
	return &iconCanvas{w: w, h: h, px: make([]byte, w*h*4)}
}

func (c *iconCanvas) set(x, y int, r, g, b uint32, a float64) {
	if x < 0 || y < 0 || x >= c.w || y >= c.h {
		return
	}
	i := (y*c.w + x) * 4
	c.px[i] = byte(float64(r)*a + float64(c.px[i])*(1-a))
	c.px[i+1] = byte(float64(g)*a + float64(c.px[i+1])*(1-a))
	c.px[i+2] = byte(float64(b)*a + float64(c.px[i+2])*(1-a))
	c.px[i+3] = byte(255*a + float64(c.px[i+3])*(1-a))
}

// rounded rect fill with 3x3 supersample for smooth edges
func (c *iconCanvas) roundRect(x0, y0, x1, y1, rad float64, r, g, b uint32) {
	for y := 0; y < c.h; y++ {
		for x := 0; x < c.w; x++ {
			cov := 0
			for sy := 0; sy < 3; sy++ {
				for sx := 0; sx < 3; sx++ {
					fx := float64(x) + (float64(sx)+0.5)/3
					fy := float64(y) + (float64(sy)+0.5)/3
					if inRound(fx, fy, x0, y0, x1, y1, rad) {
						cov++
					}
				}
			}
			if cov > 0 {
				c.set(x, y, r, g, b, float64(cov)/9)
			}
		}
	}
}

func inRound(x, y, x0, y0, x1, y1, rad float64) bool {
	if x < x0 || y < y0 || x > x1 || y > y1 {
		return false
	}
	cx, cy := x, y
	if x < x0+rad {
		cx = x0 + rad
	} else if x > x1-rad {
		cx = x1 - rad
	}
	if y < y0+rad {
		cy = y0 + rad
	} else if y > y1-rad {
		cy = y1 - rad
	}
	dx, dy := x-cx, y-cy
	return dx*dx+dy*dy <= rad*rad
}

func (c *iconCanvas) tri(ax, ay, bx, by, cx, cy float64, r, g, b uint32) {
	minX, maxX := int(minF(ax, bx, cx)), int(maxF(ax, bx, cx))+1
	minY, maxY := int(minF(ay, by, cy)), int(maxF(ay, by, cy))+1
	for y := minY; y <= maxY; y++ {
		for x := minX; x <= maxX; x++ {
			cov := 0
			for sy := 0; sy < 3; sy++ {
				for sx := 0; sx < 3; sx++ {
					px := float64(x) + (float64(sx)+0.5)/3
					py := float64(y) + (float64(sy)+0.5)/3
					if inTri(px, py, ax, ay, bx, by, cx, cy) {
						cov++
					}
				}
			}
			if cov > 0 {
				c.set(x, y, r, g, b, float64(cov)/9)
			}
		}
	}
}

func minF(a, b, c float64) float64 {
	m := a
	if b < m {
		m = b
	}
	if c < m {
		m = c
	}
	return m
}
func maxF(a, b, c float64) float64 {
	m := a
	if b > m {
		m = b
	}
	if c > m {
		m = c
	}
	return m
}

func edgeFn(ax, ay, bx, by, px, py float64) float64 {
	return (px-ax)*(by-ay) - (py-ay)*(bx-ax)
}

func inTri(px, py, ax, ay, bx, by, cx, cy float64) bool {
	d1 := edgeFn(ax, ay, bx, by, px, py)
	d2 := edgeFn(bx, by, cx, cy, px, py)
	d3 := edgeFn(cx, cy, ax, ay, px, py)
	hasNeg := d1 < 0 || d2 < 0 || d3 < 0
	hasPos := d1 > 0 || d2 > 0 || d3 > 0
	return !(hasNeg && hasPos)
}

func (c *iconCanvas) rect(x0, y0, x1, y1 float64, r, g, b uint32) {
	for y := 0; y < c.h; y++ {
		for x := 0; x < c.w; x++ {
			cov := 0
			for sy := 0; sy < 3; sy++ {
				for sx := 0; sx < 3; sx++ {
					px := float64(x) + (float64(sx)+0.5)/3
					py := float64(y) + (float64(sy)+0.5)/3
					if px >= x0 && px <= x1 && py >= y0 && py <= y1 {
						cov++
					}
				}
			}
			if cov > 0 {
				c.set(x, y, r, g, b, float64(cov)/9)
			}
		}
	}
}

// toIconResource 生成 ICONRESOURCE 字节（BITMAPINFOHEADER + 32bpp XOR + 1bpp AND）
func (c *iconCanvas) toIconResource() []byte {
	w, h := c.w, c.h
	maskRow := ((w + 31) / 32) * 4
	total := 40 + w*h*4 + maskRow*h
	buf := make([]byte, total)
	// BITMAPINFOHEADER
	put32 := func(off int, v uint32) {
		buf[off] = byte(v)
		buf[off+1] = byte(v >> 8)
		buf[off+2] = byte(v >> 16)
		buf[off+3] = byte(v >> 24)
	}
	put32(0, 40)
	put32(4, uint32(w))
	put32(8, uint32(h*2)) // XOR + AND
	buf[12] = 1
	buf[14] = 32
	// Color data bottom-up BGRA（alpha 预乘）
	base := 40
	for y := 0; y < h; y++ {
		srcRow := h - 1 - y
		for x := 0; x < w; x++ {
			si := (srcRow*w + x) * 4
			di := base + (y*w+x)*4
			a := uint32(c.px[si+3])
			buf[di] = byte(uint32(c.px[si+2]) * a / 255)   // B
			buf[di+1] = byte(uint32(c.px[si+1]) * a / 255) // G
			buf[di+2] = byte(uint32(c.px[si+0]) * a / 255) // R
			buf[di+3] = byte(a)
		}
	}
	return buf
}

// makeIcon 生成自定义图标（kind: app/play/pause/next/prev）；失败返回 0
func makeIcon(size int, kind string) uintptr {
	c := newCanvas(size, size)
	s := float64(size)
	white := func() (uint32, uint32, uint32) { return 255, 255, 255 }
	switch kind {
	case "app":
		c.roundRect(s*0.04, s*0.04, s*0.96, s*0.96, s*0.24, 0x5e, 0xe6, 0xc0)
		c.tri(s*0.38, s*0.26, s*0.38, s*0.74, s*0.74, s*0.5, 0x06, 0x2a, 0x22)
	case "play":
		r, g, b := white()
		c.tri(s*0.30, s*0.18, s*0.30, s*0.82, s*0.80, s*0.5, r, g, b)
	case "pause":
		r, g, b := white()
		c.rect(s*0.27, s*0.20, s*0.43, s*0.80, r, g, b)
		c.rect(s*0.57, s*0.20, s*0.73, s*0.80, r, g, b)
	case "next":
		r, g, b := white()
		c.tri(s*0.18, s*0.20, s*0.18, s*0.80, s*0.62, s*0.5, r, g, b)
		c.rect(s*0.66, s*0.20, s*0.80, s*0.80, r, g, b)
	case "prev":
		r, g, b := white()
		c.rect(s*0.20, s*0.20, s*0.34, s*0.80, r, g, b)
		c.tri(s*0.82, s*0.20, s*0.82, s*0.80, s*0.38, s*0.5, r, g, b)
	}
	raw := c.toIconResource()
	h, _, _ := pCreateIconFromResourceEx.Call(
		uintptr(unsafe.Pointer(&raw[0])), uintptr(len(raw)), 1 /*TRUE*/,
		0x00030000, uintptr(size), uintptr(size), 0,
	)
	runtimeKeepAlive(raw)
	return h
}

func runtimeKeepAlive(b []byte) {
	_ = syscall.GetLastError()
	_ = b
}
