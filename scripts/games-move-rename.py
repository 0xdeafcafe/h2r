#!/usr/bin/env python3
"""Carry a branch across the games/engine restructure (docs/dev/multi-game.md).

Master moved the Halo 1/Halo 3 crates to crates/games/<game>-<role> and renamed
the rewrites domain to engine. After merging master, run this on your branch: it
rewrites crate names, Rust paths, manifest paths and docs paths in the files your
branch changed since its merge base with origin/master, or in the files named on
the command line. The table of moves is MOVES below.

    python3 scripts/games-move-rename.py            # files this branch changed
    python3 scripts/games-move-rename.py a.rs b.md  # just these
"""
import os, re, subprocess, sys
root = subprocess.check_output(['git','rev-parse','--show-toplevel'], text=True).strip()
MOVES = '''tools/h1map	games/h1-map	h1map	h1-map
tools/h1objects	games/h1-objects	h1objects	h1-objects
tools/h1convert	games/h1-convert	h1convert	h1-convert
tools/h1campaign	games/h1-campaign	h1campaign	h1-campaign
tools/h1store	games/h1-store	h1store	h1-store
tools/h1-assets	games/h1-assets	h1-assets	h1-assets
formats/h1-contract	games/h1-contract	h1-contract	h1-contract
extensions/h1-runtime	games/h1-runtime	h1-runtime	h1-runtime
rewrites/sim-h1	games/h1-sim	sim-h1	h1-sim
tools/h3map	games/h3-map	h3map	h3-map
tools/h3convert	games/h3-convert	h3convert	h3-convert
tools/h3-assets	games/h3-assets	h3-assets	h3-assets
rewrites/engine	engine/engine	engine	engine
rewrites/frame-scene	engine/frame-scene	frame-scene	frame-scene
rewrites/hud-kit-core	engine/hud-kit-core	hud-kit-core	hud-kit-core
rewrites/native-render	engine/native-render	native-render	native-render
rewrites/render-bridge	engine/render-bridge	render-bridge	render-bridge
rewrites/scene-extract	engine/scene-extract	scene-extract	scene-extract
rewrites/sim-ai	engine/sim-ai	sim-ai	sim-ai
rewrites/sim-anim	engine/sim-anim	sim-anim	sim-anim
rewrites/sim-bridge	engine/sim-bridge	sim-bridge	sim-bridge
rewrites/sim-collision	engine/sim-collision	sim-collision	sim-collision
rewrites/sim-core	engine/sim-core	sim-core	sim-core
rewrites/sim-effects	engine/sim-effects	sim-effects	sim-effects
rewrites/sim-game	engine/sim-game	sim-game	sim-game
rewrites/sim-havok	engine/sim-havok	sim-havok	sim-havok
rewrites/sim-net	engine/sim-net	sim-net	sim-net
rewrites/sim-objects	engine/sim-objects	sim-objects	sim-objects
rewrites/sim-players	engine/sim-players	sim-players	sim-players
rewrites/sim-script	engine/sim-script	sim-script	sim-script
rewrites/sim-sound	engine/sim-sound	sim-sound	sim-sound
rewrites/sim-state	engine/sim-state	sim-state	sim-state
rewrites/sim-tags	engine/sim-tags	sim-tags	sim-tags
rewrites/sim-world	engine/sim-world	sim-world	sim-world
rewrites/ui-prim	engine/ui-prim	ui-prim	ui-prim
'''
moves = [l.split('\t') for l in MOVES.strip().split('\n')]
old2new = {f'crates/{o}': f'crates/{n}' for o,n,_,_ in moves}
new2old = {v:k for k,v in old2new.items()}
pkg = {a:b for _,_,a,b in moves if a!=b}                     # package renames
lib = {a.replace('-','_'):b.replace('-','_') for a,b in pkg.items()}
files = subprocess.check_output(['git','ls-files'], cwd=root, text=True).split('\n')
if sys.argv[1:]:
    files = sys.argv[1:]
else:
    base = subprocess.check_output(['git','merge-base','HEAD','origin/master'], cwd=root, text=True).strip()
    files = subprocess.check_output(['git','diff','--name-only','--diff-filter=AMR',base], cwd=root, text=True).split('\n')
    files += subprocess.check_output(['git','ls-files','--others','--exclude-standard'], cwd=root, text=True).split('\n')
files = [f for f in files if f != 'scripts/games-move-rename.py']
skip_ext = ('.png','.wav','.jpg','.webp','.bin','.iso','.ttf','.lock','.gif','.ico','.icns','.xbe','.map','.mp4','.ogg','.xma','.svg')
def text(p):
    try:
        b = open(p,'rb').read()
    except (IsADirectoryError, FileNotFoundError): return None
    if b'\0' in b[:8192] or b.startswith(b'version https://git-lfs'): return None
    try: return b.decode()
    except UnicodeDecodeError: return None
def remap(path):
    for o,n in old2new.items():
        if path == o or path.startswith(o+'/'): return n + path[len(o):]
    return path
pathpat = {o: re.compile(r'(?<![\w-])' + re.escape(o) + r'(?![\w-])') for o in old2new}
changed = 0
for f in files:
    if not f or f.endswith(skip_ext) or f.startswith(('art/','third-party/')) or f.endswith('/BUCK') or f=='BUCK': continue
    p = os.path.join(root,f); s = text(p)
    if s is None: continue
    t = s
    if os.path.basename(f) == 'Cargo.toml':
        here = os.path.dirname(f); was = new2old.get(here, here)
        def fix(m):
            q = m.group(2)
            tgt = os.path.normpath(os.path.join(was, q))
            nt = remap(tgt)
            if nt == tgt and was == here: return m.group(0)
            return m.group(1) + os.path.relpath(nt, here or '.') + m.group(3)
        t = re.sub(r'(path\s*=\s*")([^"]+)(")', fix, t)
        for a,b in pkg.items():
            t = re.sub(r'(?<![\w-])' + re.escape(a) + r'(?![\w-])', b, t)
    else:
        for o,pp in pathpat.items():
            t = pp.sub(old2new[o], t)
        for a,b in lib.items():
            t = re.sub(r'\b' + a + r'\b', b, t)       # rust paths: h1map:: -> h1_map::, sim_h1 -> h1_sim
        if not f.endswith('.rs'):
            for a,b in pkg.items():
                t = re.sub(r'(?<![\w/.-])' + re.escape(a) + r'(?![\w-])', b, t)
        else:
            t = re.sub(r'(?<![\w/.-])sim-h1(?![\w-])', 'h1-sim', t)
            for a,b in pkg.items():
                t = re.sub(r'`' + re.escape(a) + r'`', '`'+b+'`', t)
    if t != s:
        open(p,'w').write(t); changed += 1
mp = {}
for l in open(os.path.join(root, 'scripts/docs-pathmap.tsv')):
    f = l.rstrip('\n').split('\t')
    if len(f) == 3 and f[0].startswith(('docs/rewrites/', 'docs/tools/h1/', 'docs/tools/h3/', 'docs/extensions/h1-runtime/')):
        mp[f[0]] = f[1]
def docs(m):
    old = m.group(0)
    if old in mp: return mp[old]
    return 'docs/engine/' + old[len('docs/rewrites/'):] if old.startswith('docs/rewrites/') else old
dpat = re.compile(r'docs/(?:rewrites|tools/h1|tools/h3|extensions/h1-runtime)/[\w./-]*\.md')
for f in files:
    if not f: continue
    p = os.path.join(root, f); s = text(p)
    if s is None: continue
    t = dpat.sub(docs, s)
    if t != s:
        open(p, 'w').write(t); changed += 1
print('changed', changed, 'files; now cargo check the crates you touch')
