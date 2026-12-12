# -*- coding: utf-8 -*-
"""parts/*.html を 1 つの ../index.html にまとめる。画像は img/ を相対パスで参照する（埋め込まない）。

使い方（リポジトリの一番上で）:  py -3 docs/manual/parts/assemble.py
"""
import io, os, re, sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)

CSS = """
:root{--bg:#f4f6f8;--card:#fff;--ink:#17202a;--muted:#5a6673;--line:#d9dfe5;--accent:#d9520f;--soft:#fde9df;--danger:#b42318;--dsoft:#fde4e1;--code:#eef1f4}
@media(prefers-color-scheme:dark){:root{--bg:#11161b;--card:#1a2027;--ink:#e6ebf0;--muted:#9aa6b2;--line:#2c353f;--accent:#ff7a3d;--soft:#3a2116;--danger:#ff8a7a;--dsoft:#3a1714;--code:#232b33;color-scheme:dark}}
*{box-sizing:border-box}
body{margin:0;background:var(--bg);color:var(--ink);font:16px/1.8 "Yu Gothic UI","Meiryo",system-ui,sans-serif}
.wrap{max-width:900px;margin:0 auto;padding:24px 16px 64px}
h1{font-size:1.8rem;margin:0 0 8px}h2{font-size:1.35rem;margin:0 0 12px;border-bottom:3px solid var(--accent);padding-bottom:4px}h3{font-size:1.08rem;margin:24px 0 8px}
nav{background:var(--card);border:1px solid var(--line);border-radius:8px;padding:10px 18px;margin:16px 0}
nav a{color:var(--accent)}
section{background:var(--card);border:1px solid var(--line);border-radius:10px;padding:20px 22px;margin:20px 0}
ol.steps li{margin:6px 0}
figure.shot{margin:14px 0;text-align:center}
figure.shot img{max-width:100%;height:auto;border:1px solid var(--line);border-radius:6px}
figcaption{color:var(--muted);font-size:.9rem}
.missing{border:2px dashed var(--line);padding:32px;color:var(--muted)}
.note{background:var(--soft);border-radius:6px;padding:10px 14px;margin:12px 0}
.note.danger{background:var(--dsoft);border-left:5px solid var(--danger)}
table{border-collapse:collapse;width:100%;margin:10px 0;display:block;overflow-x:auto}
th,td{border:1px solid var(--line);padding:6px 10px;text-align:left;vertical-align:top}
pre{background:var(--code);padding:10px 12px;border-radius:6px;overflow-x:auto}
code,kbd{font-family:Consolas,monospace;background:var(--code);border-radius:4px;padding:0 .3em}
pre code{padding:0;background:none}
kbd{border:1px solid var(--line);font-weight:bold}
"""

missing = []

def img_check(m):
    src = m.group(1)
    if os.path.exists(os.path.join(ROOT, src.replace("/", os.sep))):
        return m.group(0)
    missing.append(src)
    return '<div class="missing">画像なし: %s</div>' % src

body, toc = [], []
for name in ("1-dc.html", "2-pc.html", "3-help.html"):
    p = os.path.join(HERE, name)
    if not os.path.exists(p):
        continue
    s = io.open(p, encoding="utf-8").read()
    for sid, title in re.findall(r'<section id="([^"]+)">\s*<h2>(.*?)</h2>', s, re.S):
        toc.append('<li><a href="#%s">%s</a></li>' % (sid, re.sub(r"<[^>]+>", "", title)))
    body.append(re.sub(r'<img[^>]*src="([^"]+)"[^>]*>', img_check, s))

html = ('<!DOCTYPE html>\n<html lang="ja"><head><meta charset="utf-8">'
        '<meta name="viewport" content="width=device-width,initial-scale=1">'
        '<title>NetGD / DC Toolbox 操作ガイド</title><style>%s</style></head><body><div class="wrap">'
        '<h1>NetGD / DC Toolbox 操作ガイド</h1><nav><ol>%s</ol></nav>%s</div></body></html>'
        % (CSS, "".join(toc), "\n".join(body)))
io.open(os.path.join(ROOT, "index.html"), "w", encoding="utf-8", newline="\n").write(html)
print("index.html", len(html))
if missing:
    sys.exit("missing images: " + ", ".join(missing))
