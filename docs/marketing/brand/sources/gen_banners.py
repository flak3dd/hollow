#!/usr/bin/env python3
"""Email + Product Hunt banner derivatives for the Dynamic Build media kit."""
import os, sys, subprocess
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import gen as G

ROOT = os.path.dirname(os.path.abspath(__file__))
P = G.P

def banner600():
    b = G.canvas(600, 200)
    b += G.rosette(96, 100, 58, lit=7, sw=2.0)
    b += G.T(190, 88, 'EVERY PROFILE,', size=34, w=800)
    b += G.T(190, 130, 'ITS OWN WORLD.', size=34, w=800)
    b += G.T(190, 168, 'The dynamic build engine - hollowbrowser.com', size=18, fill=P['dim'], w=500)
    return b

def banner1200():
    b = G.canvas(1200, 300)
    b += G.deco(1200, 300, cx=1090, cy=60, r=90, op=0.06)
    b += G.rosette(140, 150, 72, lit=7, sw=2.5)
    b += G.T(260, 118, 'EVERY PROFILE, ITS OWN WORLD.', size=46, w=800)
    b += G.T(260, 166, 'Seven stages build each profile from scratch - engine, identity, branding.', size=24, fill=P['dim'], w=500)
    b += G.chiprow(260, 198, ['7-STAGE PIPELINE', '10 COHERENCE GATES', '100% LOCAL'], size=20)
    b += G.T(260, 268, 'hollowbrowser.com', size=22, fill=P['live'], mono=True, ls=2)
    return b

def ph_gallery():
    W, H = 1270, 760
    b = G.canvas(W, H)
    b += '<rect x="50" y="50" width="1170" height="660" rx="26" fill="%s" stroke="%s" stroke-width="2"/>' % (P['plate'], P['rim'])
    b += G.deco(W, H, cx=1120, cy=140, r=140, op=0.06)
    b += G.T(100, 132, 'HOLLOW - ANTI-DETECT BROWSER FOR MACOS', size=22, fill=P['dim'], mono=True, ls=4, w=500)
    b += G.L(100, 244, ['THE BROWSER THAT', 'BUILDS ITSELF.'], size=78, gap=96, w=800)
    b += G.T(100, 424, 'Every profile gets its own engine, branding, identity and supervision -', size=26, fill=P['dim'], w=500)
    b += G.T(100, 462, 'assembled in seven stages. Coherence-graded. 100% local.', size=26, fill=P['dim'], w=500)
    b += G.chiprow(100, 502, ['7-STAGE PIPELINE', '10 COHERENCE GATES', '100% LOCAL'], size=21)
    b += G.chip(100, 580, 'UPVOTE HOLLOW ON PRODUCT HUNT', size=22, fg=P['void'], bg=P['live'], stroke=P['live'])[0]
    b += G.rosette(1060, 420, 130, lit=7, sw=3.0)
    b += G.wordmark(100, 684, s=0.5)
    return b

for name, body, w, h in [
    ('email-banner-600', banner600(), 600, 200),
    ('email-banner-wide', banner1200(), 1200, 300),
    ('producthunt-gallery', ph_gallery(), 1270, 760),
]:
    svg = os.path.join(ROOT, name + '.svg')
    with open(svg, 'w') as f:
        f.write(G.svg_doc(w, h, body))
    png = os.path.join(ROOT, 'static', name + '.png')
    subprocess.run(['rsvg-convert', svg, '-o', png], check=True)
    print('  %-24s svg=%6dB png=%8dB' % (name, os.path.getsize(svg), os.path.getsize(png)))
print('banners done')

def twitter_card():
    b = G.canvas(1200, 630)
    b += G.deco(1200, 630, cx=1050, cy=120, r=110, op=0.06)
    b += G.T(100, 150, 'ATLAS DYNAMIC BUILD ENGINE', size=24, fill=P['dim'], mono=True, ls=4, w=500)
    b += G.L(100, 300, ['EVERY PROFILE,', 'ITS OWN WORLD.'], size=76, gap=94, w=800)
    b += G.chiprow(100, 420, ['7-STAGE PIPELINE', '10 COHERENCE GATES', '100% LOCAL'], size=21)
    b += G.rosette(1010, 330, 120, lit=7, sw=3.0)
    b += G.wordmark(100, 560, s=0.55)
    return b

for name, body, w, h in [('twitter-card', twitter_card(), 1200, 630)]:
    svg = os.path.join(ROOT, name + '.svg')
    with open(svg, 'w') as f:
        f.write(G.svg_doc(w, h, body))
    png = os.path.join(ROOT, 'static', name + '.png')
    subprocess.run(['rsvg-convert', svg, '-o', png], check=True)
    print('  %-24s svg=%6dB png=%8dB' % (name, os.path.getsize(svg), os.path.getsize(png)))
print('twitter card done')
