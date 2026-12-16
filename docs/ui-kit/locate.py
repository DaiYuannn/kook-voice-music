"""Run with python locate.py PATH. Read-only. Prints paths and line numbers only."""
import os, re, sys
from pathlib import Path

rules = {
    '网页入口': r'<head\b|<link[^>]+stylesheet|import .*\.css',
    '刷新与列表': r'innerHTML|replaceChildren|setInterval|requestAnimationFrame|timeupdate|QTimer|\.after\(|DispatcherTimer',
    '渲染效果': r'backdrop-filter|blur\(|animation:|box-shadow:',
    '桌面框架': r'PySide|PyQt|tkinter|BrowserWindow|webview|WebView2|System.Windows.Forms|<Window\b|tauri|wails|fyne',
}
skip = {'.git','node_modules','venv','.venv','target','dist','build','vendor','__pycache__','kook-ui','bin','obj'}
for base, dirs, files in os.walk(sys.argv[1] if len(sys.argv)>1 else '.'):
    dirs[:] = sorted(d for d in dirs if d not in skip)
    for name in sorted(files):
        p = Path(base)/name
        if p.suffix.lower() not in '.py .html .htm .css .scss .js .ts .jsx .tsx .vue .svelte .go .rs .cs .xaml .cpp .qml .jinja .php .java'.split(): continue
        try:
            if p.is_symlink() or p.stat().st_size > 2000000 or '.min.' in name: continue
            lines = p.read_text(encoding='utf8',errors='ignore').splitlines()
            for tag, pattern in rules.items():
                hits = [str(i) for i,line in enumerate(lines,1) if re.search(pattern,line,re.I)]
                if hits: print(tag, p, ','.join(hits[:10]))
        except OSError:
            print('无法读取',p)
