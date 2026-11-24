#!/usr/bin/env python3
"""Render the PROJECT ATLAS doc set (docs/atlas) into one self-contained HTML file.

Usage: python3 scripts/render_atlas_html.py
Output: docs/atlas/PROJECT-ATLAS.html

No third-party dependencies: a small line-based Markdown renderer covering the
constructs used in the Atlas docs (headings, paragraphs, bullet/numbered lists,
pipe tables, fenced code, blockquotes, hr, inline code/bold/emphasis/links).
"""
import glob
import html
import os
import re

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
ATLAS = os.path.join(ROOT, "docs", "atlas")
OUT_PATH = os.path.join(ATLAS, "PROJECT-ATLAS.html")

LIST_RE = re.compile(r"^(\d+)[.)]\s+(.*)$")
BULLET_RE = re.compile(r"^[-*]\s+(.*)$")


def inline(s):
    s = html.escape(s, quote=False)
    s = re.sub(r"\[([^\]]+)\]\(([^)\s]+)\)", r'<a href="\2">\1</a>', s)
    s = re.sub(r"`([^`]+)`", r"<code>\1</code>", s)
    s = re.sub(r"\*\*([^*]+)\*\*", r"<strong>\1</strong>", s)
    s = re.sub(r"(?<!\*)\*([^*]+)\*(?!\*)", r"<em>\1</em>", s)
    return s


def is_table_separator(cells):
    return bool(cells) and all(re.fullmatch(r":?-{3,}:?", c) for c in cells)


def render_md(text):
    lines = text.replace("\r\n", "\n").replace("\r", "\n").split("\n")
    out = []
    i = 0
    n = len(lines)
    while i < n:
        s = lines[i].strip()
        if s.startswith("```"):
            i += 1
            buf = []
            while i < n and not lines[i].strip().startswith("```"):
                buf.append(lines[i])
                i += 1
            i += 1
            out.append('<pre class="fence"><code>' + html.escape("\n".join(buf)) + "</code></pre>")
            continue
        if not s:
            i += 1
            continue
        m = re.match(r"^(#{1,6})\s+(.*)$", s)
        if m:
            lvl = len(m.group(1))
            title = m.group(2).strip()
            anchor = "h-" + re.sub(r"[^a-z0-9]+", "-", title.lower()).strip("-")
            out.append('<h%d id="%s">%s</h%d>' % (lvl, anchor, inline(title), lvl))
            i += 1
            continue
        if s == "---":
            out.append("<hr/>")
            i += 1
            continue
        if s.startswith(">"):
            buf = []
            while i < n and lines[i].strip().startswith(">"):
                buf.append(lines[i].strip().lstrip(">").strip())
                i += 1
            out.append("<blockquote>" + "".join("<p>%s</p>" % inline(b) for b in buf if b) + "</blockquote>")
            continue
        if s.startswith("|"):
            rows = []
            while i < n and lines[i].strip().startswith("|"):
                rows.append([c.strip() for c in lines[i].strip().strip("|").split("|")])
                i += 1
            rows = [r for r in rows if not is_table_separator(r)]
            if rows:
                head = rows[0]
                t = ['<table><thead><tr>' + "".join("<th>%s</th>" % inline(c) for c in head) + "</tr></thead><tbody>"]
                for r in rows[1:]:
                    t.append("<tr>" + "".join("<td>%s</td>" % inline(c) for c in r) + "</tr>")
                t.append("</tbody></table>")
                out.append("".join(t))
            continue
        if LIST_RE.match(s):
            items = []
            ordered = True
            while i < n:
                s2 = lines[i].strip()
                mm = LIST_RE.match(s2)
                if mm:
                    ordered = True
                    items.append(mm.group(2))
                    i += 1
                    continue
                mb = BULLET_RE.match(s2)
                if mb:
                    ordered = False
                    items.append(mb.group(1))
                    i += 1
                    continue
                if s2 and items and lines[i][:1] in (" ", "\t"):
                    items[-1] += " " + s2
                    i += 1
                    continue
                break
            tag = "ol" if ordered else "ul"
            out.append("<%s>%s</%s>" % (tag, "".join("<li>%s</li>" % inline(it) for it in items), tag))
            continue
        buf = [s]
        i += 1
        while i < n:
            s2 = lines[i].strip()
            if (not s2 or s2.startswith(("#", ">", "|", "```"))
                    or LIST_RE.match(s2) or BULLET_RE.match(s2) or s2 == "---"):
                break
            buf.append(s2)
            i += 1
        out.append("<p>%s</p>" % inline(" ".join(buf)))
    return "\n".join(out)


def phase_files():
    master = os.path.join(ATLAS, "PROJECT-ATLAS.md")
    files = [master] if os.path.exists(master) else []
    phases = []
    for p in sorted(glob.glob(os.path.join(ATLAS, "phases", "Phase-*.md"))):
        num = int(re.search(r"Phase-(\d+)-", os.path.basename(p)).group(1))
        phases.append((num, p))
    phases.sort(key=lambda t: t[0])
    return files + [p for _, p in phases]


def main():
    files = phase_files()
    toc = []
    for path in files:
        with open(path, encoding="utf-8") as f:
            first = next(l for l in f if l.strip().startswith("# "))
        name = os.path.splitext(os.path.basename(path))[0]
        toc.append('<li><a href="#%s">%s</a></li>' % (name, inline(first.lstrip("# ").strip())))
    body = ['<header class="cover">']
    body.append("<h1>PROJECT ATLAS</h1>")
    body.append('<p class="sub">Aggregate Trust Matrix Program &mdash; 10-Phase Documentation Set</p>')
    body.append("</header>")
    body.append('<nav class="toc"><h2>Contents</h2><ol>%s</ol></nav>' % "".join(toc))
    for path in files:
        with open(path, encoding="utf-8") as f:
            text = f.read()
        name = os.path.splitext(os.path.basename(path))[0]
        body.append('<section id="%s">%s</section>' % (name, render_md(text)))
    page = "<!doctype html>\n" + PAGE_SHELL.replace("{{BODY}}", "\n".join(body))
    with open(OUT_PATH, "w", encoding="utf-8") as f:
        f.write(page)
    print("wrote %s (%d bytes)" % (OUT_PATH, os.path.getsize(OUT_PATH)))


PAGE_SHELL = """<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8"/>
<meta name="viewport" content="width=device-width, initial-scale=1"/>
<title>PROJECT ATLAS &mdash; Aggregate Trust Matrix Program</title>
<style>
:root { color-scheme: light; }
* { box-sizing: border-box; }
body { margin: 0; font: 16px/1.65 -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, Helvetica, Arial, sans-serif; color: #1a202c; background: #f7fafc; }
.cover { background: #1a365d; color: #fff; padding: 2.6rem 2rem 2rem; }
.cover h1 { margin: 0 0 0.3rem; font-size: 2.2rem; letter-spacing: 0.04em; }
.cover .sub { margin: 0; color: #bee3f8; font-size: 1.02rem; }
.toc, main, .cover { max-width: 60rem; }
.toc { margin: 1.6rem auto 0; padding: 1.2rem 1.6rem; background: #fff; border: 1px solid #e2e8f0; border-radius: 8px; }
.toc h2 { margin: 0 0 0.6rem; font-size: 1.1rem; color: #2a4365; }
.toc ol { margin: 0; padding-left: 1.4rem; }
.toc a { color: #2b6cb0; text-decoration: none; }
.toc a:hover { text-decoration: underline; }
main { margin: 1.6rem auto 2.5rem; padding: 0 1rem; }
section { background: #fff; border: 1px solid #e2e8f0; border-radius: 8px; padding: 1.6rem 1.8rem; margin-bottom: 1.6rem; }
section > h1 { margin-top: 0; font-size: 1.55rem; color: #1a365d; border-bottom: 2px solid #e2e8f0; padding-bottom: 0.5rem; }
h2 { color: #2c5282; font-size: 1.22rem; margin-top: 1.8rem; }
h3 { color: #2d3748; font-size: 1.05rem; }
table { border-collapse: collapse; width: 100%; margin: 0.9rem 0; font-size: 0.9rem; }
th, td { border: 1px solid #e2e8f0; padding: 0.45rem 0.6rem; text-align: left; vertical-align: top; }
th { background: #edf2f7; color: #2a4365; }
tr:nth-child(even) td { background: #f8fafc; }
pre.fence { background: #1a202c; color: #e2e8f0; padding: 0.9rem 1rem; border-radius: 6px; overflow-x: auto; font: 0.84rem/1.5 "SF Mono", Menlo, Consolas, monospace; }
code { font: 0.88em "SF Mono", Menlo, Consolas, monospace; background: #edf2f7; padding: 0.1em 0.35em; border-radius: 4px; color: #6b46c1; }
pre.fence code { background: none; color: inherit; padding: 0; }
blockquote { border-left: 4px solid #4299e1; background: #ebf8ff; margin: 0.9rem 0; padding: 0.5rem 1rem; border-radius: 0 6px 6px 0; }
blockquote p { margin: 0.3rem 0; }
ul, ol { padding-left: 1.5rem; }
li { margin: 0.25rem 0; }
hr { border: 0; border-top: 1px solid #e2e8f0; margin: 1.4rem 0; }
p { margin: 0.6rem 0; }
a { color: #2b6cb0; }
strong { color: #1a202c; }
footer.colophon { text-align: center; color: #718096; font-size: 0.85rem; margin: 0 0 2rem; }
@media print { body { background: #fff; } section, .toc { border: none; padding: 0; } .cover { background: none; color: #1a365d; } }
</style>
</head>
<body>
{{BODY}}
<footer class="colophon">Generated from <code>docs/atlas</code> by <code>scripts/render_atlas_html.py</code> &middot; self-contained HTML, no external assets</footer>
</body>
</html>"""

if __name__ == "__main__":
    main()

