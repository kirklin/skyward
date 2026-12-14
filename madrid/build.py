"""Build a madrid vendor_boot image on the host. No device I/O."""
import argparse
import json
from pathlib import Path
import struct
import tomllib

from ramdisk import pack, parse, serialize, unpack
from vendor import Image, sha, STOCK, require

HERE = Path(__file__).resolve().parent
REPO = HERE.parent
RECOVERY = 'system/bin/recovery'


# Exact modules from Global OS4.0.5.0.XEOMIXM vendor_dlkm, 4 KiB variant.
TOUCH = {
    'xiaomi_touch': 'd1ba55036251ee6f84ff288171a31f64fba92dc079dd38d8e9e1236df60623b4',
    'goodix_core_9926': '6a0a1d6ed1cac1c0944f2690af60c30272a669348e6475eac114b3d13fd420ce',
    'goodix_core': 'bf8f7417f484ba7653b228bb54333a69227f90a7128cf73a45f913bcef7f3568',
}
# The platform's modules.load.recovery already handles all external dependencies.
# Only edges within the three files belong in Skyward's private modules.dep.
TOUCH_DEP = (b'xiaomi_touch.ko:\n'
             b'goodix_core_9926.ko: xiaomi_touch.ko\n'
             b'goodix_core.ko: xiaomi_touch.ko\n')


def modinfo(data, field):
    values = [part[len(field)+1:] for part in data.split(b'\0') if part.startswith(field+b'=')]
    require(len(values) == 1, 'missing or ambiguous module field '+field.decode())
    return values[0]


def check_touch(touch, platform):
    require(set(touch) == set(TOUCH), 'incomplete touch set')
    loaded = set(platform['lib/modules/modules.load.recovery'][1].decode().splitlines())
    ready = set()
    for name, digest in TOUCH.items():
        data = touch[name]
        require(sha(data) == digest, 'wrong Global 5 module '+name)
        release = modinfo(data, b'vermagic')
        for dep in modinfo(data, b'depends').decode().split(','):
            if dep in ready:
                continue
            path = 'lib/modules/'+dep+'.ko'
            require(path in platform and dep+'.ko' in loaded, 'missing platform dependency '+dep)
            require(modinfo(platform[path][1], b'vermagic') == release, 'module version mismatch '+dep)
        ready.add(name)


def read_touch(folder):
    return {name: (folder/(name+'.ko')).read_bytes() for name in TOUCH}


THP = {
    'firmware/FpNonlive.tflite': '8f273fcb9d1dec7b73008c615dedaf9e077f388782d377a3b89caa13f9ae5f3e',
    'firmware/film_model.tflite': '34a9ff0f05955125366eab3106fed7ff1144a8c049c515a7b623d3801e67c437',
    'firmware/glove_model.tflite': 'a2201d5087890cad10d4ff540a27b6bde121b0c9c33c9b70f58c220c807a2de6',
    'firmware/madrid_goodix9926_thp_config.cfg': 'e4f643962fb439512fae9e5e1fb365b268c3a8486d8d529d62e762e9ae10f155',
    'firmware/smooth.tflite': '877eab494b647575261820ecdbb8702432b58c63e3fc2fa36fa3104e55f57d19',
    'firmware/water_check.tflite': '3a9263f337ae676e37a9b863736d41bb4489285ea133a14384802e77a3d0df64',
    'lib64/libtensorflowlite_touch_c.so': '6beb740146f0e31a30162fe8cf46ec91ac0fbe9fc3b8bbd18906667d124fac1d',
    'lib64/libtouchreport.so': '455eae7fab025fa49994d5228dbca141f4b13b9e5dd78223ae2b198bc78c22ce',
    'lib64/libtouchreport_alg.so': '7ea72b763bab04d79778fd4a9723c4dc0de171350d61b81393d9d8b660880824',
    'lib64/libtouchreport_hal.so': '7191158409bda3248782b4f43159735da005aa0b04f91070e8ee5b1cec66945e',
    'lib64/libtouchreport_sensor.so': 'c0c0003d728bf8f03f0a1f32985bf8afbf8b355839badf3b3295ade2c38e17af',
}


def read_thp(folder):
    files = {}
    for name, digest in THP.items():
        data = (folder/Path(name).name).read_bytes()
        require(sha(data) == digest, 'wrong Global 5 THP file '+name)
        files[name] = data
    return files


def arm64(path):
    data = path.read_bytes()
    require(len(data) > 64 and data[:6] == b'\x7fELF\x02\x01'
            and struct.unpack_from('<HH', data, 16) == (3, 183), 'expected Android arm64 PIE')
    return data


def text_bytes(path):
    # Git on Windows can check out text files with CRLF. Keep the
    # recovery ramdisk identical to a checkout on Linux.
    return path.read_bytes().replace(b'\r\n', b'\n')


def prepare(entries, binary, system_init, touch, worker, thp):
    require(RECOVERY in entries and 'skyward' not in entries, 'not stock recovery')
    config = text_bytes(HERE/'madrid.toml')
    profile = tomllib.loads(config.decode())
    require(profile['modules']['load'] == list(TOUCH), 'unexpected module order')
    require(not profile['touch']['writes'], 'THP requires raw frames')
    require(set(thp) == set(THP), 'unexpected THP file list')
    device = profile['device']
    require(device['codename'] == 'madrid' and device['ab'] is True, 'invalid profile')
    original = entries[RECOVERY][0]
    require(original[1] == 0o100755 and original[4] == 1, 'unexpected recovery metadata')
    require(b'madrid' in binary, 'expected a madrid build')
    result = dict(entries)
    meta = original.copy()
    meta[6] = len(binary)
    result[RECOVERY] = (meta, binary)
    ino = max(attrs[0] for attrs, data in entries.values())

    def add(name, mode, data):
        nonlocal ino
        require(name not in result, 'file collision: '+name)
        ino += 1
        result[name] = ([ino, mode, 0, 0, 1, 0, len(data), 0, 0, 0, 0, len(name)+1, 0], data)

    add('skyward', 0o40755, b'')
    add('skyward/device.toml', 0o100644, config)
    add('skyward/system-init', 0o100755, system_init)
    add('skyward/madrid-thp', 0o100755, worker)
    for folder in ('thp', 'thp/lib64', 'thp/firmware'):
        add('skyward/'+folder, 0o40755, b'')
    for name in THP:
        add('skyward/thp/'+name, 0o100644, thp[name])
    add('skyward/modules', 0o40755, b'')
    add('skyward/modules/modules.dep', 0o100644, TOUCH_DEP)
    for name in TOUCH:
        add('skyward/modules/'+name+'.ko', 0o100644, touch[name])
    for filename in ['MiSansVF.ttf', 'KirkMono-Regular.ttf', 'KirkMono-OFL.txt']:
        font = REPO/'resources/fonts'/filename
        add('skyward/'+filename, 0o100644, text_bytes(font) if filename.endswith('.txt') else font.read_bytes())
    files = REPO/'crates/skyward-pack/src'
    if 'system/etc/task_profiles.json' not in entries:
        add('system/etc/task_profiles.json', 0o100644, text_bytes(files/'task_profiles.json'))
    add('system/etc/init/skyward-mtp.rc', 0o100644, text_bytes(files/'mtp.rc'))
    return result


def build(stock, binary, system_init, touch, worker, thp):
    image = Image.parse(stock)
    require(image.build(image.fragments[1]) == stock, 'stock round trip failed')
    old = parse(unpack(image.fragments[1]))
    check_touch(touch, parse(unpack(image.fragments[0])))
    require({k: sha(v) for k, v in thp.items()} == THP, 'THP verification failed')
    want = prepare(old, binary, system_init, touch, worker, thp)
    new = image.build(pack(serialize(want)))
    built = Image.parse(new, stock=False)
    got = parse(unpack(built.fragments[1]))
    require(got == want, 'archive readback failed')
    require([k for k in old if old[k] != got[k]] == [RECOVERY], 'stock file changed')
    require(got['prop.default'] == old['prop.default'], 'stock security properties changed')
    return new, dict(device='madrid', base='OS4.0.5.0.XEOMIXM', stock=STOCK,
                     image=sha(new), skyward=sha(binary), system_init=sha(system_init),
                     size=len(new), added=sorted(set(got)-set(old)), replaced=RECOVERY,
                     original_entries=len(old), entries=len(got), dtb=sha(image.dtb),
                     bootconfig=sha(image.config), ramdisks=[sha(p) for p in built.fragments],
                     thp=THP, worker=sha(worker), touch_4k=TOUCH, stock_props_unchanged=True, external_vbmeta_matches=False,
                     hardware_tested=False)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ['stock', 'binary', 'system-init', 'modules', 'worker', 'thp', 'out']:
        parser.add_argument('--'+name, type=Path, required=True)
    opt = parser.parse_args()
    require(opt.stock.is_file() and opt.binary.is_file() and opt.system_init.is_file(),
            'regular input files required')
    json_path = opt.out.with_suffix('.json')
    require(opt.out.suffix == '.img' and not opt.out.exists() and not json_path.exists(),
            'choose a new .img path')
    output, report = build(opt.stock.read_bytes(), arm64(opt.binary), arm64(opt.system_init),
                           read_touch(opt.modules), arm64(opt.worker), read_thp(opt.thp))
    with opt.out.open('xb') as f:
        f.write(output)
    require(sha(opt.out.read_bytes()) == report['image'], 'disk readback failed')
    with json_path.open('x', encoding='utf8') as f:
        json.dump(report, f, indent=2)
    print('Experimental image only. Stock external vbmeta does not authenticate it.')
    print(report['image'])


if __name__ == '__main__':
    main()
