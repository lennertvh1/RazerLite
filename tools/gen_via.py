"""Build src-tauri/src/via_devices.json from VIA keyboard definitions (the-via/keyboards, GPL-3.0).

Keeps, per keyboard: USB ids, name, matrix size, and the custom-UI controls of its menus
(label, type, VIA channel, value id, options), which is what RazerLite needs to show and
change lighting. Usage: python3 tools/gen_via.py <the-via/keyboards checkout> <out.json> [vendor dir ...]
"""
import glob, json, os, sys

root, out = sys.argv[1], sys.argv[2]
vendors = sys.argv[3:] or ['keychron']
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

devices = []
for vendor in vendors:
    for f in sorted(glob.glob(os.path.join(root, 'v3', vendor, '**', '*.json'), recursive=True)):
        d = json.load(open(f))
        menus = [m for m in d.get('menus', []) if isinstance(m, dict)]
        devices.append({
            'vid': hexint(d['vendorId']), 'pid': hexint(d['productId']), 'name': d['name'],
            'rows': d.get('matrix', {}).get('rows'), 'cols': d.get('matrix', {}).get('cols'),
            'controls': controls(menus),
        })
json.dump({'source': 'Generated from the-via/keyboards (GPL-3.0) by tools/gen_via.py', 'devices': devices}, open(out, 'w'), separators=(',', ':'))
print(f"{len(devices)} keyboards, {sum(1 for d in devices if d['controls'])} with lighting controls, {os.path.getsize(out)//1024} KB")
