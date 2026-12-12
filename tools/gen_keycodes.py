"""Build web/src/qmk_keycodes.json from QMK's quantum/keycodes.h (GPL-2.0+): name -> value for every
keycode, plus the shortest alias of each, so the keymap editor can show and pick keycodes the way VIA does.
Usage: python3 tools/gen_keycodes.py <qmk_firmware checkout> <out.json>"""
import json, re, sys

src = open(sys.argv[1] + '/quantum/keycodes.h').read()
values, aliases = {}, {}
for name, val in re.findall(r'^\s+([A-Z][A-Z0-9_]+)\s*=\s*(0x[0-9A-Fa-f]+),', src, re.M):
    values[name] = int(val, 16)
for alias, target in re.findall(r'^\s+([A-Z][A-Z0-9_]+)\s*=\s*([A-Z][A-Z0-9_]+),', src, re.M):
    aliases.setdefault(target, []).append(alias)
out = {}
for name, v in values.items():
    if name.startswith('QK_') and name.endswith('_MAX'):
        continue
    short = min([name] + aliases.get(name, []), key=len)
    out[name] = {'v': v, 's': short}
json.dump(out, open(sys.argv[2], 'w'), separators=(',', ':'))
print(len(out), 'keycodes')
