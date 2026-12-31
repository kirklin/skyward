"""Run with MADRID_STOCK set to an unmodified Global 5 vendor_boot.img."""
import os
from pathlib import Path
import struct
import unittest
import tomllib

import ramdisk
import vendor
import build


class Archive(unittest.TestCase):
    def test_madrid_touch(self):
        profile = tomllib.loads((build.HERE/'madrid.toml').read_text(encoding='utf-8'))
        self.assertEqual(profile['touch']['writes'], [])
        self.assertEqual(profile['partitions']['mounted'], [])

    def test_roundtrip(self):
        record = ([1, 0o100644, 0, 0, 1, 0, 3, 0, 0, 0, 0, 4, 0], b'abc')
        data = ramdisk.serialize({'bin': record})
        assert ramdisk.parse(ramdisk.unpack(ramdisk.pack(data))) == {'bin': record}

    def test_bad_path(self):
        with self.assertRaises(ValueError):
            ramdisk.parse(ramdisk.serialize({'../a': ([0]*13, b'x')}))

    def test_bad_lz4(self):
        for chunk in [b'', ramdisk.MAGIC+b'x', ramdisk.MAGIC+b'\x01\0\0\0']:
            with self.assertRaises(ValueError):
                ramdisk.unpack(chunk)


@unittest.skipUnless(os.getenv('MADRID_STOCK'), 'MADRID_STOCK not provided')
class Global(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.raw = Path(os.environ['MADRID_STOCK']).read_bytes()
        cls.img = vendor.Image.parse(cls.raw)

    def test_identity(self):
        self.assertEqual(self.raw, self.img.build(self.img.fragments[1]))

    def test_invalid_images(self):
        for offset in [0, 8, 12, 24, 2116, 2120, 4096, vendor.FOOTER, vendor.FOOTER+12]:
            with self.subTest(offset=offset):
                bad = bytearray(self.raw)
                bad[offset] ^= 1
                with self.assertRaises(ValueError):
                    vendor.Image.parse(bad, stock=False)
        with self.assertRaises(ValueError):
            vendor.Image.parse(self.raw[:-1])

    def test_fragment_overlap_and_ambiguity(self):
        pos = vendor.PAGE+vendor.align(sum(map(len, self.img.fragments)))+vendor.align(len(self.img.dtb))
        for off in [4, 108+8, 216+4, 216+8]:
            bad = bytearray(self.raw)
            bad[pos+off] ^= 1
            with self.assertRaisesRegex(ValueError, 'fragment range|ramdisk type'):
                vendor.Image.parse(bad, stock=False)

    def test_modified_input_is_not_stock(self):
        altered = self.img.build(self.img.fragments[1]+b'123')
        with self.assertRaisesRegex(ValueError, 'unmodified'):
            vendor.Image.parse(altered)

    def test_missing_and_oversized_fragment(self):
        for part in (b'', bytes(90 << 20)):
            with self.assertRaises(ValueError):
                self.img.build(part)

    def test_original_properties(self):
        records = ramdisk.parse(ramdisk.unpack(self.img.fragments[1]))
        self.assertEqual(len(records), 1032)
        touch = {name: name.encode() for name in build.TOUCH}
        thp = {name: name.encode() for name in build.THP}
        new = build.prepare(records, b'madrid_test', b'test', touch, b'worker', thp)
        self.assertEqual(new['skyward/madrid-thp'][1], b'worker')
        for name in build.THP:
            self.assertEqual(new['skyward/thp/'+name][1], thp[name])
            self.assertFalse(name.endswith('.bin'))
        with self.assertRaises(ValueError):
            build.prepare(records, b'madrid_test', b'test', touch, b'worker', {})
        self.assertEqual(new['skyward/modules/modules.dep'][1], build.TOUCH_DEP)
        for name, data in touch.items():
            self.assertEqual(new['skyward/modules/'+name+'.ko'][1], data)
        self.assertEqual(new['prop.default'], records['prop.default'])
        self.assertEqual(new['sepolicy'], records['sepolicy'])
        self.assertEqual([k for k in records if records[k] != new[k]], [build.RECOVERY])
        with self.assertRaises(ValueError):
            build.prepare(new, b'madrid_test', b'test', touch, b'worker', thp)

    @unittest.skipUnless(os.getenv('MADRID_THP'), 'MADRID_THP not provided')
    def test_exact_thp(self):
        thp = build.read_thp(Path(os.environ['MADRID_THP']))
        self.assertEqual({name: vendor.sha(data) for name, data in thp.items()}, build.THP)
        self.assertIn("lib64/libtouchreport.so", thp)
        self.assertIn("firmware/madrid_goodix9926_thp_config.cfg", thp)
        self.assertNotIn("lib64/libtouchreport1.so", thp)
        self.assertFalse(any('firmware_madrid' in name for name in thp))

    @unittest.skipUnless(os.getenv('MADRID_MODULES'), 'MADRID_MODULES not provided')
    def test_exact_drivers_and_external_dependencies(self):
        touch = build.read_touch(Path(os.environ['MADRID_MODULES']))
        platform = ramdisk.parse(ramdisk.unpack(self.img.fragments[0]))
        build.check_touch(touch, platform)
        for name in touch:
            with self.assertRaisesRegex(ValueError, 'wrong Global 5 module'):
                build.check_touch({**touch, name: touch[name]+b'x'}, platform)
        with self.assertRaisesRegex(ValueError, 'incomplete touch set'):
            build.check_touch({}, platform)
        platform.pop('lib/modules/miev.ko')
        with self.assertRaisesRegex(ValueError, 'missing platform dependency'):
            build.check_touch(touch, platform)

    def test_ambiguous_version(self):
        with self.assertRaisesRegex(ValueError, 'ambiguous'):
            build.modinfo(b'vermagic=1\0vermagic=2\0', b'vermagic')


if __name__ == '__main__':
    unittest.main()
