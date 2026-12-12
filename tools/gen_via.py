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

def entry(d):
    menus = [m for m in d.get('menus', []) if isinstance(m, dict)]
    return {
        'vid': hexint(d['vendorId']), 'pid': hexint(d['productId']), 'name': d['name'],
        'rows': d.get('matrix', {}).get('rows'), 'cols': d.get('matrix', {}).get('cols'),
        'controls': controls(menus),
    }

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
json.dump({'source': 'Generated from the-via/keyboards (GPL-3.0) by tools/gen_via.py', 'devices': devices}, open(out, 'w'), separators=(',', ':'))
print(f"{len(devices)} keyboards, {sum(1 for d in devices if d['controls'])} with lighting controls, {os.path.getsize(out)//1024} KB")
