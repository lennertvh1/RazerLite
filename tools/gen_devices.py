"""Build src/devices.json from an OpenRazer checkout (GPL-2.0-or-later).

For every supported USB PID it records:
  * name, type and limits (from the daemon's hardware classes)
  * which features the Linux driver exposes for it (CREATE_DEVICE_FILE in probe)
  * for each feature, the exact protocol steps the driver performs: which
    razer_chroma_* builder it calls, with which constant arguments, and which
    transaction id. Found by simulating the driver's `switch (usb_pid)` blocks.

Usage: python3 tools/gen_devices.py <openrazer-dir> <out.json>
"""
import ast, json, os, re, sys

ROOT, OUT = sys.argv[1], sys.argv[2]
DRV = os.path.join(ROOT, 'driver')
HW = os.path.join(ROOT, 'daemon', 'openrazer_daemon', 'hardware')
DRIVERS = {'mouse': 'razermouse_driver', 'kbd': 'razerkbd_driver', 'accessory': 'razeraccessory_driver'}


def strip_comments(s):
    s = re.sub(r'/\*.*?\*/', lambda m: '\n' * m.group(0).count('\n'), s, flags=re.S)
    return re.sub(r'//[^\n]*', '', s)


def block_end(s, i):
    """s[i] == '{' (or '('); return index just past the matching close."""
    open_c = s[i]; close_c = '}' if open_c == '{' else ')'
    depth = 0
    while True:
        c = s[i]
        if c == open_c: depth += 1
        elif c == close_c:
            depth -= 1
            if depth == 0: return i + 1
        i += 1


def split_args(a):
    out, depth, cur = [], 0, ''
    for c in a:
        if c in '([': depth += 1
        if c in ')]': depth -= 1
        if c == ',' and depth == 0: out.append(cur.strip()); cur = ''
        else: cur += c
    if cur.strip(): out.append(cur.strip())
    return out


# ---------------------------------------------------------------- constants and PIDs
CONSTS, PIDS = {}, {}
for f in os.listdir(DRV):
    if not f.endswith('.h'): continue
    h = strip_comments(open(os.path.join(DRV, f)).read())
    for n, v in re.findall(r'^#define\s+([A-Z][A-Z0-9_]+)\s+(0x[0-9A-Fa-f]+|\d+)\b', h, re.M):
        if n.startswith('USB_DEVICE_ID_'): PIDS[n] = int(v, 0)
        else: CONSTS.setdefault(n, int(v, 0))
    for body in re.findall(r'enum\s+\w*\s*\{([^}]*)\}', h):
        for n, v in re.findall(r'([A-Z][A-Z0-9_]+)\s*=\s*(0x[0-9A-Fa-f]+|\d+)', body):
            CONSTS.setdefault(n, int(v, 0))

SIGS = {}
_cc = strip_comments(open(os.path.join(DRV, 'razerchromacommon.c')).read())
for fn, params in re.findall(r'struct razer_report (razer_\w+)\(([^)]*)\)', _cc):
    SIGS[fn] = [re.findall(r'(\w+)\s*$', p.strip())[0] if p.strip() not in ('', 'void') else '' for p in params.split(',')]

TOKEN = re.compile(
    r'(?P<switch>\bswitch\s*\()'
    r'|(?P<loop>\b(?:for|while)\s*\()'
    r'|(?P<brk>\bbreak\s*;)'
    r'|(?P<build>(?P<bvar>\w+)\s*=\s*(?P<bfn>razer_chroma_\w+|razer_naga_trinity_\w+)\s*\()'
    r'|(?P<tid>(?P<tvar>\w+)\.transaction_id\.id\s*=\s*(?P<tval>0x[0-9a-fA-F]+)\s*;)'
    r'|(?P<send>razer_send_payload\s*\((?P<sargs>[^;]*?)\)\s*;)'
    r'|(?P<assign>\b(?P<avar>[a-z_]\w*)\s*=\s*(?P<aval>[A-Z][A-Z0-9_]+|0x[0-9a-fA-F]+)\s*;)'
    r'|(?P<create>CREATE_DEVICE_FILE\s*\([^,]+,\s*&dev_attr_(?P<attr>\w+)\s*\))'
)


def run(text, pid, ev, top=True):
    """Simulate C control flow for one PID. Appends events; returns True on `break`."""
    i = 0
    while True:
        m = TOKEN.search(text, i)
        if not m: return False
        if m.group('switch') or m.group('loop'):
            p = m.end() - 1
            pe = block_end(text, p)
            cond = text[p:pe]
            b = text.index('{', pe)
            be = block_end(text, b)
            block = text[b + 1:be - 1]
            if m.group('switch') and re.search(r'usb_pid|idProduct|product_id', cond):
                target = None; dflt = None; depth = 0; j = 0
                for lm in re.finditer(r'[{}]|\bcase\s+(\w+)\s*:|\bdefault\s*:', block):
                    t = lm.group(0)
                    if t == '{': depth += 1; continue
                    if t == '}': depth -= 1; continue
                    if depth: continue
                    if t.startswith('default'):
                        if dflt is None: dflt = lm.end()
                    elif PIDS.get(lm.group(1)) == pid and target is None:
                        target = lm.end()
                start = target if target is not None else dflt
                if start is not None: run(block[start:], pid, ev, False)
            else:
                # Other switches / loops: walk the whole body, their breaks are their own.
                run(block, pid, ev, False)
            i = be
            continue
        if m.group('brk'):
            return True
        if m.group('build'):
            p = m.end() - 1
            pe = block_end(text, p)
            ev.append(('build', m.group('bvar'), m.group('bfn'), split_args(text[p + 1:pe - 1])))
            i = pe; continue
        if m.group('tid'):
            ev.append(('tid', m.group('tvar'), int(m.group('tval'), 16)))
        elif m.group('send'):
            vm = re.search(r'&(\w+)\s*,\s*&\w+\s*$', m.group('sargs'))
            if vm: ev.append(('send', vm.group(1)))
        elif m.group('create'):
            ev.append(('create', m.group('attr')))
        elif m.group('assign'):
            v = m.group('aval')
            val = int(v, 16) if v.startswith('0x') else CONSTS.get(v)
            if val is not None: ev.append(('assign', m.group('avar'), val))
        i = m.end()


def classify_arg(a, rgb_offsets, env, pname):
    a = a.strip()
    if a in env: return {'c': env[a]}
    if re.fullmatch(r'&\s*rgb1?', a): return {'rgb': 0}
    if re.fullmatch(r'&\s*rgb2', a): return {'rgb': 1}
    m = re.match(r'^\(?\s*(?:unsigned\s+char|u8|int)?\s*\)?\s*(0x[0-9A-Fa-f]+|\d+)$', a)
    if m: return {'c': int(m.group(1), 0)}
    if a in CONSTS: return {'c': CONSTS[a]}
    m = re.search(r'&\s*buf\[(\d+)\]', a)
    if m and 'rgb' in a:
        return {'rgb': rgb_offsets.index(int(m.group(1)))}
    if a in ('buf', '&buf[0]') or re.fullmatch(r'\(struct razer_rgb\s*\*\)\s*buf', a):
        return {'rgb': 0}
    name = re.sub(r'[^a-z0-9_]', '', a.lower())
    if re.fullmatch(r'buf\[\d+\]', a) and pname: name = pname.lower()
    for key, sem in [('dpi_x', 'dpi_x'), ('dpi_y', 'dpi_y'), ('dpi', 'dpi'), ('poll', 'polling_rate'), ('idle', 'idle_time'),
                     ('threshold', 'threshold'), ('bright', 'brightness'), ('direction', 'direction'), ('speed', 'speed'),
                     ('count', 'count'), ('active', 'active_stage'), ('state', 'state'), ('effect', 'effect'), ('led', 'led_id')]:
        if key in name: return {'v': sem}
    return {'v': '?' + a}


def steps_for(fn_body, pid):
    ev = []
    run(fn_body, pid, ev)
    cur, steps, env = {}, [], {}
    for e in ev:
        if e[0] == 'assign': env[e[1]] = e[2]
        elif e[0] == 'build':
            offs = sorted({int(x) for a in e[3] for x in re.findall(r'&\s*buf\[(\d+)\]', a) if 'rgb' in a})
            names = SIGS.get(e[2], [])
            cur[e[1]] = {'fn': e[2], 'tid': None,
                         'args': [classify_arg(a, offs, env, names[k] if k < len(names) else '') for k, a in enumerate(e[3])]}
        elif e[0] == 'tid' and e[1] in cur: cur[e[1]]['tid'] = e[2]
        elif e[0] == 'send' and e[1] in cur:
            st = cur[e[1]]
            steps.append({'fn': st['fn'], 'tid': st['tid'] if st['tid'] is not None else 0xFF, 'args': st['args']})
    return steps


# ---------------------------------------------------------------- daemon metadata
# Razer wireless from before HyperSpeed (2019) used plain 2.4 GHz receivers.
LEGACY_24GHZ = ('Razer Mamba 2012', 'Razer Mamba Chroma', 'Razer Naga Epic Chroma', 'Razer Lancehead', 'Razer Mamba Wireless', 'Razer Atheris')

def link_type(full):
    """How this USB product ID connects: wired, bluetooth, hyperpolling, hyperspeed or 2.4ghz."""
    if '(Bluetooth)' in full: return 'bluetooth'
    if 'HyperPolling' in full: return 'hyperpolling'
    if '(Wired)' in full: return 'wired'
    if re.search(r'\((Wireless|Receiver)\)|Wireless|HyperSpeed|Receiver', full):
        return '2.4ghz' if full.startswith(LEGACY_24GHZ) else 'hyperspeed'
    return None

def daemon_devices():
    out = {}
    for fname, dtype in [('mouse.py', 'mouse'), ('keyboards.py', 'keyboard'), ('accessory.py', 'accessory'),
                         ('mouse_mat.py', 'mousemat'), ('headsets.py', 'headset'), ('core.py', 'accessory'), ('monitor.py', 'accessory')]:
        path = os.path.join(HW, fname)
        if not os.path.exists(path): continue
        tree = ast.parse(open(path).read())
        classes = {}
        for node in tree.body:
            if not isinstance(node, ast.ClassDef): continue
            attrs = {}
            for st in node.body:
                if isinstance(st, ast.Assign) and len(st.targets) == 1 and isinstance(st.targets[0], ast.Name):
                    try: attrs[st.targets[0].id] = ast.literal_eval(st.value)
                    except Exception: pass
            doc = ast.get_docstring(node) or ''
            m = re.search(r'Class for the (Razer .+)', doc)
            classes[node.name] = {'bases': [b.id for b in node.bases if isinstance(b, ast.Name)], 'attrs': attrs,
                                  'name': m.group(1).strip() if m else None}

        def get(cn, key, seen=()):
            c = classes.get(cn)
            if not c or cn in seen: return None
            if key in c['attrs']: return c['attrs'][key]
            for b in c['bases']:
                v = get(b, key, seen + (cn,))
                if v is not None: return v
            return None

        for cn, c in classes.items():
            pid = get(cn, 'USB_PID')
            if not isinstance(pid, int) or not c['name']: continue
            name = re.sub(r'\s*\((Wired|Wireless|Receiver|USB|Bluetooth)[^)]*\)', '', c['name']).strip()
            conn = re.search(r'\((Wired|Wireless|Receiver)[^)]*\)', c['name'])
            out.setdefault(pid, {
                'name': name, 'fullName': c['name'], 'type': dtype,
                'connection': conn.group(1) if conn else None, 'link': link_type(c['name']),
                'dpiMax': get(cn, 'DPI_MAX'), 'pollRates': get(cn, 'POLL_RATES'),
                'waveDirs': get(cn, 'WAVE_DIRS'), 'methods': get(cn, 'METHODS') or [],
            })
    return out


# ---------------------------------------------------------------- main
meta = daemon_devices()
recipes, recipe_ids = [], {}
def intern(steps):
    key = json.dumps(steps, sort_keys=True)
    if key not in recipe_ids:
        recipe_ids[key] = len(recipes); recipes.append(steps)
    return recipe_ids[key]

devices = []
unknown_vars = {}
for drv, base in DRIVERS.items():
    src = strip_comments(open(os.path.join(DRV, base + '.c')).read())
    attr_fns = {n: (r if r != 'NULL' else None, w if w != 'NULL' else None)
                for n, r, w in re.findall(r'static DEVICE_ATTR\(\s*(\w+)\s*,\s*\w+\s*,\s*(\w+)\s*,\s*(\w+)\s*\)', src)}
    bodies = {}
    for m in re.finditer(r'static ssize_t (razer_attr_\w+)\s*\([^)]*\)\s*\{', src):
        bodies[m.group(1)] = src[m.end() - 1:block_end(src, m.end() - 1)][1:-1]
    pm = re.search(r'static int razer_\w*probe\s*\([^)]*\)\s*\{', src)
    probe = src[pm.end() - 1:block_end(src, pm.end() - 1)][1:-1]
    # PIDs this driver binds to
    table = re.search(r'static const struct hid_device_id razer_devices\[\]\s*=\s*\{(.*?)\};', src, re.S).group(1)
    pids = sorted({PIDS[n] for n in re.findall(r'(USB_DEVICE_ID_RAZER_\w+)', table) if n in PIDS})
    for pid in pids:
        ev = []
        run(probe, pid, ev)
        attrs = sorted({e[1] for e in ev if e[0] == 'create'})
        feats = {}
        for a in attrs:
            r, w = attr_fns.get(a, (None, None))
            f = {}
            for kind, fn in (('r', r), ('w', w)):
                if fn and fn in bodies:
                    st = steps_for(bodies[fn], pid)
                    if st:
                        f[kind] = intern(st)
                        for s in st:
                            for x in s['args']:
                                if 'v' in x and x['v'].startswith('?'): unknown_vars[x['v']] = unknown_vars.get(x['v'], 0) + 1
            if f: feats[a] = f
        md = meta.get(pid, {})
        devices.append({'pid': pid, 'driver': drv, 'name': md.get('name') or next((n for n, v in PIDS.items() if v == pid and n.startswith('USB_DEVICE_ID_RAZER_')), hex(pid)).replace('USB_DEVICE_ID_', '').replace('_', ' ').title(),
                        'type': md.get('type') or {'mouse': 'mouse', 'kbd': 'keyboard', 'accessory': 'accessory'}[drv],
                        'connection': md.get('connection'), 'link': md.get('link'), 'dpiMax': md.get('dpiMax'), 'pollRates': md.get('pollRates'),
                        'waveDirs': md.get('waveDirs'), 'features': feats})

# Headsets live in a separate driver with a different protocol; list them so the UI can say so.
kraken = strip_comments(open(os.path.join(DRV, 'razerkraken_driver.c')).read())
ktable = re.search(r'static const struct hid_device_id razer_devices\[\]\s*=\s*\{(.*?)\};', kraken, re.S).group(1)
seen = {d['pid'] for d in devices}
for n in re.findall(r'(USB_DEVICE_ID_RAZER_\w+)', ktable):
    pid = PIDS.get(n)
    if pid is None or pid in seen: continue
    md = meta.get(pid, {})
    devices.append({'pid': pid, 'driver': 'kraken', 'name': md.get('name') or n.replace('USB_DEVICE_ID_', '').replace('_', ' ').title(),
                    'type': 'headset', 'features': {}, 'unsupported': 'Kraken headsets use a different protocol that RazerLite does not speak yet.'})

json.dump({'source': 'Generated from OpenRazer (GPL-2.0-or-later) by tools/gen_devices.py', 'recipes': recipes, 'devices': devices},
          open(OUT, 'w'), separators=(',', ':'))
print(f'{len(devices)} devices, {len(recipes)} unique recipes, {os.path.getsize(OUT) // 1024} KB')
print('unresolved arguments:', sorted(unknown_vars.items(), key=lambda x: -x[1])[:25])
