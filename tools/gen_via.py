"""Build src-tauri/src/via_devices.json from VIA keyboard definitions (the-via/keyboards, GPL-3.0),
plus the definitions Keychron ships in its own QMK fork (Keychron/qmk_firmware, GPL-2.0+; K Pro, Max, HE...
models that aren't in the VIA list).

Keeps, per keyboard: USB ids, name, matrix size, and the custom-UI controls of its menus
(label, type, VIA channel, value id, options), which is what RazerLite needs to show and
change lighting. Usage: python3 tools/gen_via.py <the-via/keyboards checkout> <out.json> [--keychron <Keychron/qmk_firmware checkout> ...]
(each --keychron checkout may be a sparse checkout of any branch; the VIA list wins on duplicates).
"""
import glob, json, os, sys

root, out = sys.argv[1], sys.argv[2]
extra = [a for i, a in enumerate(sys.argv[3:]) if sys.argv[3:][i - 1] == '--keychron'] if len(sys.argv) > 3 else []
vendors = ['keychron']
hexint = lambda v: int(v, 16) if isinstance(v, str) else int(v)

def controls(menu, path=()):
    found = []
    if isinstance(menu, dict):
        label = menu.get('label')
        c = menu.get('content')
        if 'type' in menu and isinstance(c, list) and len(c) >= 3 and isinstance(c[1], int):
            found.append({'name': c[0], 'label': label, 'group': ' / '.join(path), 'type': menu['type'], 'channel': c[1], 'id': c[2],
                          'options': menu.get('options'), 'showIf': menu.get('showIf')})
        else:
            sub = path + ((label,) if label else ())
            for v in (c if isinstance(c, list) else []):
                found += controls(v, sub)
    elif isinstance(menu, list):
        for v in menu:
            found += controls(v, path)
    return found

def kle_keys(rows):
    """KLE layout -> [x, y, w, h, row, col, encoder, r, rx, ry] per key (decals and option alternatives dropped)."""
    keys = []
    c = {'x': 0.0, 'y': 0.0, 'r': 0.0, 'rx': 0.0, 'ry': 0.0, 'w': 1.0, 'h': 1.0, 'd': False}
    for row in rows if isinstance(rows, list) else []:
        if not isinstance(row, list):
            continue
        for it in row:
            if isinstance(it, dict):
                if 'r' in it: c['r'] = it['r']
                if 'rx' in it: c['rx'] = it['rx']; c['x'] = c['rx']; c['y'] = c['ry']
                if 'ry' in it: c['ry'] = it['ry']; c['x'] = c['rx']; c['y'] = c['ry']
                c['x'] += it.get('x', 0); c['y'] += it.get('y', 0)
                c['w'] = it.get('w', c['w']); c['h'] = it.get('h', c['h'])
                if it.get('d'): c['d'] = True
                continue
            labels = str(it).split('\n')
            pos = labels[0].split(',') if labels else []
            opt = labels[8] if len(labels) > 8 else ''
            enc = labels[9] if len(labels) > 9 else ''
            if not c['d'] and len(pos) == 2 and all(p.strip().isdigit() for p in pos) and (not opt or opt.split(',')[-1].strip() == '0'):
                e = int(enc[1:]) if enc.startswith('e') and enc[1:].isdigit() else -1
                k = [round(c['x'], 3), round(c['y'], 3), c['w'], c['h'], int(pos[0]), int(pos[1]), e]
                if c['r']: k += [c['r'], c['rx'], c['ry']]
                keys.append(k)
            c['x'] += c['w']
            c['w'] = c['h'] = 1.0
            c['d'] = False
        c['y'] += 1
        c['x'] = c['rx']
    return keys

layouts, layout_ids = [], {}
customs, custom_ids = [], {}

def intern(table, ids, value):
    key = json.dumps(value, separators=(',', ':'))
    if key not in ids:
        ids[key] = len(table)
        table.append(value)
    return ids[key]

def entry(d):
    menus = [m for m in d.get('menus', []) if isinstance(m, dict)]
    keys = kle_keys(d.get('layouts', {}).get('keymap'))
    custom = [{'name': c.get('name'), 'title': c.get('title'), 'short': c.get('shortName')} for c in d.get('customKeycodes') or [] if isinstance(c, dict)]
    e = {
        'vid': hexint(d['vendorId']), 'pid': hexint(d['productId']), 'name': d['name'],
        'rows': d.get('matrix', {}).get('rows'), 'cols': d.get('matrix', {}).get('cols'),
        'controls': controls(menus),
    }
    if keys: e['layout'] = intern(layouts, layout_ids, keys)
    if custom: e['custom'] = intern(customs, custom_ids, custom)
    return e

def load(f):
    try:
        d = json.load(open(f, encoding='utf-8-sig'))
        return entry(d) if isinstance(d, dict) and 'vendorId' in d and 'productId' in d and 'name' in d else None
    except Exception as e:
        print('skip', f, e, file=sys.stderr)
        return None

by_id = {}
for vendor in vendors:
    for f in sorted(glob.glob(os.path.join(root, 'v3', vendor, '**', '*.json'), recursive=True)):
        e = load(f)
        if e: by_id[(e['vid'], e['pid'])] = e
via_count = len(by_id)
for k in extra:
    files = sorted(glob.glob(os.path.join(k, 'keyboards', 'keychron', '**', '*.json'), recursive=True))
    for f in files:
        if 'via' not in f.lower():
            continue
        e = load(f)
        if not e or e['vid'] != 0x3434:
            continue
        old = by_id.get((e['vid'], e['pid']))
        # The VIA list wins; between Keychron's own files, keep the one with the most controls (newest firmware has more).
        if old is None or (old.get('_kc') and len(e['controls']) > len(old['controls'])):
            e['_kc'] = True
            by_id[(e['vid'], e['pid'])] = e
devices = [dict((k, v) for k, v in e.items() if k != '_kc') for e in sorted(by_id.values(), key=lambda e: (e['name'], e['pid']))]
print(f"{via_count} from the VIA list, {len(devices) - via_count} more from Keychron's firmware")
json.dump({'source': 'Generated from the-via/keyboards (GPL-3.0) and Keychron/qmk_firmware (GPL-2.0+) by tools/gen_via.py',
           'devices': devices, 'layouts': layouts, 'customKeycodes': customs}, open(out, 'w'), separators=(',', ':'))
print(f"{len(layouts)} distinct layouts, {len(customs)} custom keycode sets")
print(f"{len(devices)} keyboards, {sum(1 for d in devices if d['controls'])} with lighting controls, {os.path.getsize(out)//1024} KB")
