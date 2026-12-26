"""Legacy LZ4 + newc. Operate in memory, never extract stock paths to disk."""
import struct
import lz4.block
from vendor import align, require

BLOCK = 8 << 20
MAGIC = b'\x02\x21\x4c\x18'


def unpack(blob):
    require(blob[:4] == MAGIC, 'expected legacy LZ4')
    out = bytearray()
    at = 4
    while at < len(blob):
        require(at+4 <= len(blob), 'short LZ4 block')
        n, = struct.unpack_from('<I', blob, at)
        at += 4
        if n == 0:
            require(at == len(blob), 'bytes after LZ4 terminator')
            break
        require(n <= len(blob)-at, 'truncated LZ4 block')
        out.extend(lz4.block.decompress(blob[at:at+n], uncompressed_size=BLOCK))
        require(len(out) <= 256 << 20, 'ramdisk exceeds limit')
        at += n
    return bytes(out)


def pack(data):
    out = bytearray(MAGIC)
    for i in range(0, len(data), BLOCK):
        chunk = lz4.block.compress(data[i:i+BLOCK], mode='high_compression',
                                   compression=12, store_size=False)
        out.extend(struct.pack('<I', len(chunk)))
        out.extend(chunk)
    return bytes(out)


def parse(data):
    records = {}
    at = 0
    while True:
        require(data[at:at+6] == b'070701' and at+110 <= len(data), 'bad newc header')
        fields = [int(data[i:i+8], 16) for i in range(at+6, at+110, 8)]
        at += 110
        n = fields[11]
        require(0 < n <= len(data)-at and data[at+n-1] == 0, 'bad path')
        name = data[at:at+n-1].decode('utf8')
        require(name and '\x00' not in name and not name.startswith('/') and
                '..' not in name.split('/') and name not in records, 'ambiguous path')
        at = align(at+n, 4)
        end = at+fields[6]
        require(end <= len(data), 'bad file size')
        if name == 'TRAILER!!!':
            require(not fields[6] and not any(data[end:]), 'extra data after trailer')
            return records
        records[name] = (fields, data[at:end])
        at = align(end, 4)


def serialize(records):
    out = bytearray()
    for name, (fields, data) in list(records.items()) + [('TRAILER!!!', ([0]*13, b''))]:
        encoded = name.encode('utf8')+b'\0'
        values = fields.copy()
        values[6] = len(data)
        values[11] = len(encoded)
        out.extend(b'070701'+b''.join(f'{v:08x}'.encode('ascii') for v in values))
        out.extend(encoded)
        out.extend(bytes(-len(out) % 4))
        out.extend(data)
        out.extend(bytes(-len(out) % 4))
    return bytes(out)
