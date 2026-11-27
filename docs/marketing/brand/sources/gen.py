#!/usr/bin/env python3
"""Hollow media kit - parametric SVG masters rendered to PNG via rsvg-convert.

Palette: Midnight Atlas (BRAND-KIT.md). Fonts fall back Inter->Helvetica/Arial,
JetBrains Mono->Menlo when brand fonts are absent on the render host.
"""
import math, os, subprocess, html

ROOT = os.path.dirname(os.path.abspath(__file__))
DOCS = os.path.abspath(os.path.join(ROOT, '..', '..', '..'))
P = {'void':'#08090C','plate':'#111319','rim':'#1B1E26','peri':'#A3B8FF',
     'indigo':'#5B79F2','halo':'#7C9CFF','live':'#33DDA0','pearl':'#F6F8FC',
     'amber':'#FFB454','veto':'#FF5C5C','dim':'#8A93A6'}
FF = "Inter, 'Helvetica Neue', Helvetica, Arial, sans-serif"
FM = "'JetBrains Mono', Menlo, Monaco, 'Courier New', monospace"
EMIT = []

def esc(s):
    return html.escape(str(s), quote=True)

def hxgeo(r):
    k = 0.8660254 * r
    return f'M0,{-r} L{-k},{-r/2} L{-k},{r/2} L0,{r} L{k},{r/2} L{k},{-r/2} Z'

def defs():
    return ('<defs>'
        f'<linearGradient id="mg" x1="0" y1="0" x2="0" y2="1">'
        f'<stop offset="0" stop-color="{P["peri"]}"/>'
        f'<stop offset="1" stop-color="{P["indigo"]}"/></linearGradient>'
        f'<radialGradient id="halo"><stop offset="0" stop-color="{P["halo"]}" stop-opacity="0.30"/>'
        f'<stop offset="1" stop-color="{P["halo"]}" stop-opacity="0"/></radialGradient>'
        f'<path id="hx" d="{hxgeo(100)}"/>'
        '</defs>')

def rosette(cx, cy, r, lit=7, stroke=None, sw=2.5, op=1.0, unlit_op=0.38):
    stroke = stroke or P['peri']
    d = math.sqrt(3)
    centers = [(0.0, 0.0)]
    for a in (30, 90, 150, 210, 270, 330):
        rad = math.radians(a)
        centers.append((d*r*math.cos(rad), -d*r*math.sin(rad)))
    out = []
    for i, (dx, dy) in enumerate(centers):
        x, y = cx+dx, cy+dy
        if i < lit:
            out.append(f'<use href="#hx" xlink:href="#hx" transform="translate({x:.1f},{y:.1f}) '
                f'scale({r/100:.4f})" fill="url(#mg)" stroke="none" opacity="{op:.2f}"/>')
        else:
            w = sw*100.0/r
            out.append(f'<use href="#hx" xlink:href="#hx" transform="translate({x:.1f},{y:.1f}) '
                f'scale({r/100:.4f})" fill="none" stroke="{stroke}" stroke-width="{w:.2f}" '
                f'opacity="{unlit_op*op:.2f}"/>')
    return ''.join(out)

def wordmark(x, y, s=1.0):
    return (f'<g transform="translate({x},{y}) scale({s})">'
        f'<rect x="0" y="-66" width="132" height="132" rx="30" fill="url(#mg)"/>'
        + rosette(66, 0, 40, lit=0, stroke=P['pearl'], sw=3.0, op=0.9, unlit_op=0.9)
        + f'<text x="156" y="16" font-family="{FF}" font-weight="700" font-size="66" '
        f'letter-spacing="12" fill="{P["pearl"]}">HOLLOW</text>'
        + f'<text x="160" y="54" font-family="{FM}" font-weight="500" font-size="21" '
        f'letter-spacing="9" fill="{P["dim"]}">BROWSER</text></g>')

def T(x, y, s, size=28, fill=None, w=700, mono=False, anchor='start', ls=None, op=None):
    fill = fill or P['pearl']
    a = f'font-family="{FM if mono else FF}" font-size="{size}" font-weight="{w}" fill="{fill}"'
    if anchor != 'start': a += f' text-anchor="{anchor}"'
    if ls: a += f' letter-spacing="{ls}"'
    if op is not None: a += f' opacity="{op}"'
    return f'<text x="{x}" y="{y}" {a}>{esc(s)}</text>'

def L(x, y, lines, size=28, gap=None, **kw):
    gap = gap or int(size*1.3)
    return ''.join(T(x, y+i*gap, ln, size=size, **kw) for i, ln in enumerate(lines))

def chip(x, y, label, size=20, fg=None, bg=None, stroke=None, pad=14):
    fg = fg or P['pearl']; bg = bg or P['plate']; stroke = stroke or P['rim']
    h = size + 20
    w = int(pad*2 + 0.62*size*len(label))
    return (f'<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="{h/2:.0f}" fill="{bg}" stroke="{stroke}"/>'
        + T(x+w/2, y+h/2+size*0.36, label, size=size, fill=fg, mono=True, w=500, anchor='middle', ls=1)
        ), w

def chiprow(x, y, labels, size=20, gap=12, fg=None, bg=None, stroke=None):
    out = []; cx = x
    for lb in labels:
        c, w = chip(cx, y, lb, size=size, fg=fg, bg=bg, stroke=stroke)
        out.append(c); cx += w + gap
    return ''.join(out)

def dots(x, y, n, active, r=7, gap=26, fill=None):
    fill = fill or P['peri']
    out = []
    for i in range(n):
        c = fill if i == active else P['rim']
        out.append(f'<circle cx="{x+i*gap}" cy="{y}" r="{r}" fill="{c}"/>')
    return ''.join(out)

def deco(w, h, cx=None, cy=None, r=None, op=0.06):
    cx = cx if cx is not None else w*0.86
    cy = cy if cy is not None else h*0.2
    r = r if r is not None else min(w, h)*0.42
    g = f'<ellipse cx="{cx}" cy="{cy}" rx="{r*2.2:.0f}" ry="{r*2.2:.0f}" fill="url(#halo)"/>'
    g += rosette(cx, cy, r, lit=0, sw=2.0, op=op, unlit_op=op)
    return g

EMIT_APPEND = None

def svg_doc(w, h, body):
    return ('<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" '
        f'width="{w}" height="{h}" viewBox="0 0 {w} {h}">{defs()}{body}</svg>')

def canvas(w, h):
    return f'<rect width="{w}" height="{h}" fill="{P["void"]}"/>'

def og_base(w, h, title, sub, chips=(), ros=None, tsize=64, kicker='HOLLOW / MEDIA KIT'):
    gap = int(tsize * 1.22)
    b = canvas(w, h) + deco(w, h)
    b += T(90, 96, kicker, size=23, fill=P['dim'], mono=True, ls=4, w=500)
    b += L(90, 96 + gap + 14, title, size=tsize, gap=gap, w=800)
    b += T(90, 96 + (len(title)+1)*gap + 22, sub, size=27, fill=P['dim'], w=500)
    cy = 96 + (len(title)+2)*gap + 40
    if chips:
        b += chiprow(90, cy, list(chips), size=22)
    if ros:
        rx, ry, rr, rl = ros
        b += rosette(rx, ry, rr, lit=rl, sw=3.0)
    b += wordmark(90, h - 60, s=0.58)
    return b

STAGES = [
 ('1', 'ENGINE RESOLUTION', 'A stock Chromium engine is discovered or vendored - the crowd worth blending into.', 'CHROME / CHROMIUM / BRAVE / EDGE'),
 ('2', 'DYNAMIC BRANDING', 'A per-profile app bundle is built on demand, stamp-checked, reused while valid.', 'BRANDSTAMP / ICON / MENUBAR'),
 ('3', 'SESSION COMPOSITION', 'Isolated jar, encrypted proxy attach, singleton locks cleared.', 'SOCKS5H / CONNECT / REMOTE DNS'),
 ('4', 'IDENTITY SURFACE', 'Overrides applied per target after attach - locale before UA, never a launch flag.', 'TZ / LOCALE / GEO / UA'),
 ('5', 'TARGET SUPERVISION', 'A browser-level watcher re-applies the surface to every tab and iframe before first navigation.', 'WAITFORDEBUGGER / ONE WATCHER'),
 ('6', 'TRUST MATRIX', 'Four pillars, ten gates, three bands - graded, auto-fixed, re-scored.', 'READY / CAUTION / VETO'),
 ('7', 'PASSIVE OBSERVATION', 'WAF headers and cookie flips seen in the browser process - never from the page.', 'PHASE 5 FORK / ZERO LEAKS'),
 ('S', 'SEED DERIVATION', 'One seed drives UA, canvas, audio and font noise - deterministic per profile.', 'ENTROPY / REPRODUCIBLE'),
 ('R', 'ROUTE LOCK', 'Exit IP verified by echo probes before identity derives from geo.', 'ECHO / WATERFALL'),
 ('T', 'TRUST HISTORY', 'Previous matrix scores bias the next build - feedback as input.', 'FEEDBACK / GOVERNOR'),
]

def stage_card(idx):
    import textwrap
    num, title, sub, tags = STAGES[idx]
    b = canvas(1600, 900)
    b += f'<rect x="60" y="60" width="1480" height="780" rx="28" fill="{P["plate"]}" stroke="{P["rim"]}" stroke-width="2"/>'
    b += deco(1600, 900, cx=1340, cy=680, r=150)
    b += T(110, 165, 'THE DYNAMIC BUILD', size=24, fill=P['dim'], mono=True, ls=5, w=500)
    b += wordmark(1150, 165, s=0.45)
    b += T(96, 560, num, size=290, fill='url(#mg)', w=800)
    b += T(450, 300, title, size=66, w=800, ls=1)
    sl = textwrap.wrap(sub, 56)[:2]
    b += L(450, 380, sl, size=29, gap=42, fill=P['dim'], w=500)
    b += chiprow(450, 520, tags.split(' / '), size=20)
    b += rosette(1330, 470, 130, lit=min(idx + 1, 7), sw=3.0)
    b += dots(110, 770, 10, idx)
    return b

def hero():
    b = canvas(2400, 1350)
    b += deco(2400, 1350, cx=2080, cy=330, r=300, op=0.07)
    b += T(120, 200, 'ATLAS DYNAMIC BUILD ENGINE', size=26, fill=P['dim'], mono=True, ls=6, w=500)
    b += L(120, 420, ['EVERY PROFILE,', 'ITS OWN WORLD.'], size=150, gap=185, w=800)
    b += T(126, 730, 'Hollow builds each browser profile from scratch - engine, identity,', size=36, fill=P['dim'], w=500)
    b += T(126, 785, 'branding and supervision - assembled in seven stages, in seconds.', size=36, fill=P['dim'], w=500)
    b += chiprow(120, 870, ['7-STAGE PIPELINE', '10 COHERENCE GATES', '100% LOCAL'], size=24)
    b += rosette(2060, 700, 230, lit=7, sw=3.5)
    b += T(2060, 1030, '01 - 07', size=30, fill=P['dim'], mono=True, anchor='middle', ls=3)
    b += wordmark(120, 1240, s=0.8)
    return b

def og_image():
    return og_base(1600, 840, ['EVERY PROFILE,', 'ITS OWN WORLD'],
        'The dynamic build engine - seven stages, one profile at a time.',
        chips=('7 STAGES', '10 GATES', '100% LOCAL'), ros=(1240, 520, 130, 7), tsize=68)

def reel_cover():
    W, H = 1080, 1920
    b = canvas(W, H)
    b += deco(W, H, cx=880, cy=330, r=250, op=0.07)
    b += T(90, 260, 'THE DYNAMIC BUILD', size=30, fill=P['live'], mono=True, ls=5, w=600)
    b += L(90, 380, ['ONE BROWSER.', 'BUILT FOR', 'EVERY PROFILE.'], size=88, gap=102, w=800)
    b += L(90, 680, ['Hollow assembles the engine, the identity and the',
                     'branding for every profile - in seconds.'], size=30, gap=42, fill=P['dim'], w=500)
    stages7 = ['ENGINE RESOLUTION', 'DYNAMIC BRANDING', 'SESSION COMPOSITION',
               'IDENTITY SURFACE', 'TARGET SUPERVISION', 'TRUST MATRIX', 'PASSIVE OBSERVATION']
    y0 = 790
    for i, s in enumerate(stages7):
        yy = y0 + i * 76
        b += T(90, yy, '0%d' % (i + 1), size=28, fill=P['live'], mono=True, w=600)
        b += T(170, yy, s, size=30, w=600)
        if i < 6:
            b += '<line x1="104" y1="%d" x2="104" y2="%d" stroke="%s" stroke-width="3"/>' % (yy + 18, yy + 58, P['rim'])
    b += chiprow(90, 1300, ['STAMP-VERIFIED', '10/10 GATES'], size=22)
    b += chip(90, 1400, 'DOWNLOAD - HOLLOWBROWSER.COM', size=24, fg=P['void'], bg=P['live'], stroke=P['live'])[0]
    b += wordmark(90, 1528, s=0.40)
    return b

def ring(cx, cy, r, score, color):
    c = 2 * math.pi * r
    frac = min(score / 100.0, 1.0)
    return (f'<circle cx="{cx}" cy="{cy}" r="{r}" fill="none" stroke="{P["rim"]}" stroke-width="16"/>'
        f'<circle cx="{cx}" cy="{cy}" r="{r}" fill="none" stroke="{color}" stroke-width="16" '
        f'stroke-linecap="round" stroke-dasharray="{c*frac:.1f} {c*(1-frac):.1f}" '
        f'transform="rotate(-90 {cx} {cy})"/>'
        + T(cx, cy + 18, '%g' % score, size=56, fill=color, w=800, anchor='middle'))

def matrix_card():
    b = canvas(1600, 900)
    b += '<rect x="60" y="60" width="1480" height="780" rx="28" fill="%s" stroke="%s" stroke-width="2"/>' % (P['plate'], P['rim'])
    b += deco(1600, 900, cx=1400, cy=200, r=160, op=0.05)
    b += T(110, 165, 'TRUST MATRIX - ONE CLICK REPAIR', size=24, fill=P['dim'], mono=True, ls=5, w=500)
    b += wordmark(1300, 165, s=0.42)
    b += ring(420, 470, 120, 11.0, P['veto'])
    b += T(420, 660, 'BEFORE - VETO', size=26, fill=P['dim'], mono=True, anchor='middle', ls=2)
    b += T(800, 500, '->', size=80, fill=P['peri'], anchor='middle')
    b += ring(1180, 470, 120, 76.6, P['live'])
    b += T(1180, 660, 'AFTER ONE CLICK - READY', size=26, fill=P['live'], mono=True, anchor='middle', ls=2)
    b += chiprow(210, 730, ['TIMEZONE', 'LOCALE', 'GEO', 'UA', 'FONT', 'CANVAS', 'WEBGL', 'AUDIO', 'WEBRTC', 'HINTS'], size=16, gap=10)
    return b

def phone(cx, cy, w, h, label, rows, dim_bars=False):
    x, y = cx - w/2, cy - h/2
    o = f'<rect x="{x:.0f}" y="{y:.0f}" width="{w}" height="{h}" rx="24" fill="{P["void"]}" stroke="{P["rim"]}" stroke-width="2"/>'
    o += T(cx, y + 46, label, size=21, fill=P['dim'], mono=True, anchor='middle', ls=2)
    y0 = y + 96
    for i, (nm, col) in enumerate(rows):
        yy = y0 + i * 60
        o += T(x + 24, yy + 12, nm.upper(), size=18, fill=P['dim'], mono=True, w=500)
        if dim_bars:
            o += f'<rect x="{x+24:.0f}" y="{yy+24:.0f}" width="{w-48}" height="10" rx="5" fill="{P["rim"]}"/>'
        else:
            o += f'<rect x="{x+24:.0f}" y="{yy+24:.0f}" width="{(w-48)*0.86:.0f}" height="10" rx="5" fill="{col}" opacity="0.9"/>'
        o += f'<circle cx="{x+w-34:.0f}" cy="{yy+29:.0f}" r="6" fill="{col}"/>'
    return o

def masks_card():
    b = canvas(1600, 900)
    b += '<rect x="60" y="60" width="1480" height="780" rx="28" fill="%s" stroke="%s" stroke-width="2"/>' % (P['plate'], P['rim'])
    b += deco(1600, 900, cx=1400, cy=200, r=150, op=0.05)
    b += T(110, 165, 'FINGERPRINT PARITY - RAW VS HOLLOW', size=24, fill=P['dim'], mono=True, ls=5, w=500)
    b += wordmark(1300, 165, s=0.42)
    raw = [('Canvas', P['veto']), ('WebGL', P['veto']), ('Audio', P['veto']),
           ('Fonts', P['amber']), ('Timezone', P['veto']), ('UA', P['veto'])]
    hll = [(nm, P['live']) for nm, _ in raw]
    b += phone(390, 500, 280, 440, 'RAW PROFILE', raw, dim_bars=True)
    b += phone(1210, 500, 280, 440, 'HOLLOW PROFILE', hll)
    b += T(800, 510, '->', size=80, fill=P['peri'], anchor='middle')
    b += chiprow(390, 760, ['DETERMINISTIC SEEDS', 'COHERENT OS / UA / GPU'], size=18)
    b += chip(1090, 760, 'WEBRTC BLOCKED', size=18, fg=P['live'], bg=P['void'], stroke=P['live'])[0]
    return b

def phases_card():
    import textwrap
    b = canvas(1600, 900)
    b += '<rect x="60" y="60" width="1480" height="780" rx="28" fill="%s" stroke="%s" stroke-width="2"/>' % (P['plate'], P['rim'])
    b += T(110, 165, 'OBSERVATION WITHOUT EXPOSURE', size=24, fill=P['dim'], mono=True, ls=5, w=500)
    b += wordmark(1300, 165, s=0.42)
    cols = [('PHASE 1', 'REQUEST HEADERS', 'CNAME chains and cookie flips seen from the browser process.'),
            ('PHASE 2', 'RESPONSE HEADERS', 'WAF verdicts and set-cookie captured before the page.'),
            ('PHASE 3', 'COOKIE LIFECYCLE', 'Full jar diffs, flips and mutations over time.')]
    for i, (ph, tt, dd) in enumerate(cols):
        x = 110 + i * 460
        b += f'<rect x="{x}" y="230" width="420" height="330" rx="20" fill="{P["void"]}" stroke="{P["live"]}" stroke-opacity="0.45" stroke-width="2"/>'
        b += T(x + 28, 292, ph, size=22, fill=P['live'], mono=True, ls=3)
        b += T(x + 28, 342, tt, size=30, w=700)
        b += L(x + 28, 396, textwrap.wrap(dd, 34)[:3], size=22, gap=32, fill=P['dim'], w=500)
        b += chip(x + 28, 490, 'SHIPPED', size=17, fg=P['live'], bg=P['void'], stroke=P['live'])[0]
    b += '<rect x="110" y="600" width="1340" height="190" rx="20" fill="none" stroke="%s" stroke-width="2" stroke-dasharray="10 8"/>' % P['peri']
    b += T(140, 662, 'PHASE 4 - FINGERPRINT SURFACE', size=24, fill=P['peri'], mono=True, ls=2)
    b += chip(140, 692, 'IN PROGRESS', size=17, fg=P['peri'], bg=P['void'], stroke=P['peri'])[0]
    b += T(140, 762, 'Canvas, WebGL, audio and font noise injected pre-render.', size=22, fill=P['dim'], w=500)
    b += T(820, 662, 'PHASE 5 - FORK OBSERVERS', size=24, fill=P['dim'], mono=True, ls=2)
    b += chip(820, 692, 'DESIGNED', size=17, fg=P['dim'], bg=P['void'], stroke=P['rim'])[0]
    b += T(820, 762, 'Subprocess fork observers - the page never sees the tap.', size=22, fill=P['dim'], w=500)
    return b

def stages_hero():
    b = canvas(2400, 1350)
    b += deco(2400, 1350, cx=2130, cy=280, r=260, op=0.06)
    b += T(120, 220, 'SEVEN STAGES. ONE PROFILE.', size=26, fill=P['dim'], mono=True, ls=6, w=500)
    b += L(120, 430, ['THE DYNAMIC BUILD', 'PIPELINE'], size=110, gap=135, w=800)
    b += T(126, 690, 'From stock engine discovery to passive WAF observation - every stage', size=34, fill=P['dim'], w=500)
    b += T(126, 742, 'rebuilds the browser around a single profile. From scratch. Locally.', size=34, fill=P['dim'], w=500)
    labels = ['01 ENGINE RESOLUTION', '02 DYNAMIC BRANDING', '03 SESSION COMPOSITION', '04 IDENTITY SURFACE',
              '05 TARGET SUPERVISION', '06 TRUST MATRIX', '07 PASSIVE OBSERVATION']
    for ri, row in enumerate([labels[:4], labels[4:]]):
        cx = 120
        for lb in row:
            c, w = chip(cx, 850 + ri * 90, lb, size=21)
            cx += w + 18
    b += dots(120, 1090, 10, 0, r=8, gap=34)
    b += T(120, 1160, 'STAGE 01 OF 10 - BUILD INPUTS APPLIED AT LAUNCH', size=22, fill=P['dim'], mono=True, ls=3)
    b += wordmark(120, 1250, s=0.8)
    return b

def write_svg(name, body, w=1600, h=900):
    path = os.path.join(ROOT, name + '.svg')
    tmp = path + '.tmp'
    with open(tmp, 'w') as f:
        f.write(svg_doc(w, h, body))
    os.replace(tmp, path)
    EMIT.append((name, path))

MASTERS = [
    ('hero-atlas-dynamic-build', hero, 2400, 1350),
    ('stages-hero', stages_hero, 2400, 1350),
    ('og-atlas-dynamic-build', og_image, 1600, 840),
    ('reel-07-dynamic-build-cover', reel_cover, 1080, 1920),
    ('card-trust-matrix-repair', matrix_card, 1600, 900),
    ('card-fingerprint-masks', masks_card, 1600, 900),
    ('card-observation-phases', phases_card, 1600, 900),
]

def main():
    os.makedirs(os.path.join(ROOT, 'static'), exist_ok=True)
    for name, fn, w, h in MASTERS:
        write_svg(name, fn(), w, h)
    for i in range(10):
        write_svg('card-stage-%02d' % (i + 1), stage_card(i), 1600, 900)
    for name, path in EMIT:
        png = os.path.join(ROOT, 'static', name + '.png')
        subprocess.run(['rsvg-convert', path, '-o', png], check=True)
    print('WROTE %d SVG masters + %d rendered PNGs' % (len(EMIT), len(EMIT)))
    for name, path in EMIT:
        png = os.path.join(ROOT, 'static', name + '.png')
        print('  %-38s svg=%6dB png=%8dB' % (name, os.path.getsize(path), os.path.getsize(png)))

if __name__ == '__main__':
    main()
