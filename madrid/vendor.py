"""Offline vendor_boot v4 codec for the original madrid Global 4.0.5.0 image.

Only the unsigned, embedded AVB hash descriptor is updated. The signed external
vbmeta is neither read nor patched. This is not a Xiaomi-signed image.
"""
import hashlib
import struct
from dataclasses import dataclass

STOCK = '0f3d3afa8b53b8ba697a3ec14511641fe3cc7da2236231b3f3ac585013141c18'
SIZE = 128 << 20
PAGE = 4096
FOOTER = SIZE - 64


def require(ok, message):
    if not ok:
        raise ValueError(message)


def sha(data):
    return hashlib.sha256(data).hexdigest()


def align(n, step=PAGE):
    return (n + step - 1) // step * step


@dataclass
class Image:
    header: bytes
    fragments: list[bytes]
    dtb: bytes
    rows: list[bytes]
    config: bytes
    avb: bytes
    footer: bytes

    @staticmethod
    def parse(data, *, stock=True):
        require(len(data) == SIZE, 'wrong partition size')
        magic, version, page, _, _, ram = struct.unpack_from('<8s5I', data)
        require((magic, version, page) == (b'VNDRBOOT', 4, PAGE), 'not madrid v4')
        hs, dtbs, _, ts, count, stride, cs = struct.unpack_from('<IIQIIII', data, 2096)
        require((hs, count, stride, ts) == (2128, 3, 108, 324), 'unexpected table')
        at = PAGE
        chunks = []
        for n in (ram, dtbs, ts, cs):
            require(0 < n <= SIZE - at, 'section outside image')
            chunks.append(data[at:at+n])
            require(not any(data[at+n:at+align(n)]), 'nonzero section padding')
            at += align(n)
        buf, dtb, table, config = chunks
        rows, fragments, off = [], [], 0
        for i in range(count):
            row = table[i*stride:(i+1)*stride]
            length, offset, kind, name = struct.unpack_from('<III32s', row)
            require(offset == off and length and off+length <= len(buf), 'invalid fragment range')
            require(kind == (1, 2, 0)[i], 'unexpected ramdisk type')
            require(name.rstrip(b'\0') == (b'', b'recovery', b'16K')[i], 'unexpected ramdisk name')
            fragments.append(buf[off:off+length])
            off += length
            rows.append(row)
        require(off == ram, 'unreferenced ramdisk data')
        footer = data[FOOTER:]
        tag, major, minor, orig, pos, length = struct.unpack_from('>4sIIQQQ', footer)
        require((tag, major, minor, orig, pos, length) == (b'AVBf', 1, 0, at, at, 640), 'bad AVB footer')
        require(pos + length <= SIZE - PAGE, 'AVB out of range')
        require(not data[pos+length:FOOTER].strip(b'\0'), 'unexpected data after AVB')
        avb = data[pos:pos+length]
        require(avb[:4] == b'AVB0' and struct.unpack_from('>QQI', avb, 12) == (0, 384, 0),
                'expected unsigned stock hash footer')
        require(struct.unpack_from('>Q', avb, 96)[0] == 0, 'descriptor offset')
        require(struct.unpack_from('>QQQ', avb, 256) == (2, 192, at), 'hash descriptor')
        require(avb[280:312].rstrip(b'\0') == b'sha256', 'wrong hash algorithm')
        require(struct.unpack_from('>4I', avb, 312) == (11, 32, 32, 0), 'descriptor lengths')
        require(avb[388:399] == b'vendor_boot', 'wrong AVB partition')
        require(hashlib.sha256(avb[399:431]+data[:at]).digest() == avb[431:463], 'AVB mismatch')
        if stock:
            require(sha(data) == STOCK, 'only unmodified OS4.0.5.0.XEOMIXM is supported')
        return Image(data[:PAGE], fragments, dtb, rows, config, avb, footer)

    def build(self, recovery):
        require(0 < len(recovery) < SIZE, 'invalid recovery size')
        hdr = bytearray(self.header)
        fragments = [self.fragments[0], recovery, self.fragments[2]]
        ram = b''.join(fragments)
        struct.pack_into('<I', hdr, 24, len(ram))
        rows = bytearray()
        offset = 0
        for row, fragment in zip(self.rows, fragments):
            rows.extend(struct.pack('<II', len(fragment), offset))
            offset += len(fragment)
            rows.extend(row[8:])
        data = bytearray(hdr)
        for block in (ram, self.dtb, rows, self.config):
            data += block
            data += bytes(-len(data) % PAGE)
        at = len(data)
        require(at <= SIZE - 65536 - PAGE, 'insufficient space for AVB')
        avb = bytearray(self.avb)
        struct.pack_into('>Q', avb, 272, at)
        h = hashlib.sha256(avb[399:431])
        h.update(data)
        avb[431:463] = h.digest()
        footer = bytearray(self.footer)
        struct.pack_into('>QQ', footer, 12, at, at)
        data += avb
        data += bytes(FOOTER - len(data))
        data += footer
        result = bytes(data)
        checked = Image.parse(result, stock=False)
        require(checked.fragments == fragments and checked.dtb == self.dtb and
                checked.config == self.config, 'round trip changed sections')
        require([r[8:] for r in checked.rows] == [r[8:] for r in self.rows],
                'fragment type, name or board ID changed')
        return result
