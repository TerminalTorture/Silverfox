"""Generate only synthetic test inputs in a supplied scratch directory."""
import hashlib
from pathlib import Path
import struct
import sys
from PIL import Image, ImageDraw

dest = Path(sys.argv[1])
dest.mkdir(exist_ok=True, parents=True)
width, height = 1312, 800
# A dark left half and bright right half become top and bottom after rotation.
# Every site is a single Bayer measurement. No thumbnail or embedded JPEG.
raster = bytearray()
for y in range(height):
    for x in range(width):
        value = 1200 if x < width // 2 else 36000
        raster.extend(struct.pack('<H', value + 150 * ((x & 1) + (y & 1))))

def dng(order="<", payload=None, **changes):
    if payload is None:
        payload = raster if order == "<" else swap_words(raster)
    fields = {
        254: (4, 0), 256: (4, width), 257: (4, height), 258: (3, 16), 259: (3, 1),
        262: (3, 32803), 271: (2, b'Silverfox\0'), 272: (2, b'Test sensor\0'),
        273: (4, 1024), 274: (3, 6), 277: (3, 1), 278: (4, height), 279: (4, len(payload)),
        33421: (3, 2, 2), 33422: (1, 0, 1, 1, 2), 50706: (1, 1, 4, 0, 0),
        50708: (2, b'Silverfox Test\0'), 50714: (3, 256), 50717: (4, 65535),
        50829: (4, 8, 6, 792, 1306), 50719: (4, 10, 8), 50720: (4, 1280, 768),
        50721: (10, 1,1, 0,1, 0,1, 0,1, 1,1, 0,1, 0,1, 0,1, 1,1), 50778: (3, 21)
    }
    for tag, value in changes.items():
        if value is None:
            del fields[int(tag)]
        else:
            fields[int(tag)] = value
    marker = b'II' if order == '<' else b'MM'
    header = struct.pack(order + '2sHI', marker, 42, 8)
    return (header + encoded_ifd(fields, 8, 512, order)).ljust(1024, b'\0') + payload

def ifd(fields, extra_offset, order):
    head = bytearray(struct.pack(order + 'H', len(fields)))
    extra = bytearray()
    lengths = {1:1,2:1,3:2,4:4,7:1,10:8,11:4}
    for tag, (kind, *values) in sorted(fields.items()):
        data = values[0] if kind in (2, 7) else struct.pack(
            order + {1:'B',3:'H',4:'I',10:'i',11:'f'}[kind]*len(values), *values)
        count = len(data) // lengths[kind]
        if len(data) > 4:
            offset = extra_offset + len(extra)
            extra.extend(data)
            extra.extend(b'\0' * (-len(extra) % 4))
            data = struct.pack(order + 'I', offset)
        head.extend(struct.pack(order + 'HHI4s', tag, kind, count, data))
    head.extend(b'\0'*4)
    return head, extra

def encoded_ifd(fields, base, extra_offset, order):
    head, extra = ifd(fields, extra_offset, order)
    return head.ljust(extra_offset - base, b'\0') + extra

def swap_words(data):
    result = bytearray(data)
    result[::2], result[1::2] = data[1::2], data[::2]
    return result

def pack_msb(depth):
    samples = (value[0] >> (16 - depth) for value in struct.iter_unpack('<H', raster))
    result = bytearray()
    bits = 0
    used = 0
    for value in samples:
        bits = (bits << depth) | value
        used += depth
        while used >= 8:
            used -= 8
            result.append(bits >> used)
            bits &= (1 << used) - 1
    assert used == 0
    return result

def packed_bayer(order, make, model, bits, payload, maker, pattern, orientation):
    marker = b'II' if order == '<' else b'MM'
    fields = {
        254: (4, 0), 256: (4, width), 257: (4, height), 258: (3, bits), 259: (3, 1),
        262: (3, 32803), 271: (2, make), 272: (2, model), 273: (4, 1024), 274: (3, orientation),
        277: (3, 1), 278: (4, height), 279: (4, len(payload)), 33421: (3, 2, 2),
        33422: (1, *pattern), 34665: (4, 512),
    }
    header = struct.pack(order + '2sHI', marker, 42, 8)
    image = (header + encoded_ifd(fields, 8, 384, order)).ljust(512, b'\0')
    exif = encoded_ifd({37500: (7, maker)}, 512, 640, order)
    return (image + exif).ljust(1024, b'\0') + payload

def lossless_tile(w, h):
    def marker(n, data):
        return bytes([255, n]) + struct.pack('>H', len(data) + 2) + data
    # One Huffman symbol, a zero difference, yields a uniform 16-bit Bayer tile.
    frame = marker(0xc3, struct.pack('>BHHBBBB', 16, h, w, 1, 1, 0x11, 0))
    table = marker(0xc4, b'\0\x01' + bytes(16))
    scan = marker(0xda, b'\x01\x01\0\x01\0\0')
    return b'\xff\xd8' + frame + table + scan + bytes((w * h + 7) // 8 + 4) + b'\xff\xd9'

(dest/'rotated.dng').write_bytes(dng())
(dest/'big-endian.dng').write_bytes(dng(order=">"))
for depth in (12, 14):
    (dest/f'packed-{depth}.dng').write_bytes(dng(payload=pack_msb(depth),
            **{'258': (3, depth), '50714': (3, 256 >> (16 - depth)), '50717': (4, (1 << depth) - 1)}))
tiles = {'273': None, '278': None, '279': None, '322': (4, width),
         '323': (4, height), '324': (4, 1024)}
(dest/'tiled.dng').write_bytes(dng(**tiles, **{'325': (4, len(raster))}))
lossless = lossless_tile(width, height)
(dest/'lossless.dng').write_bytes(dng(payload=lossless, **tiles,
        **{'259': (3, 7), '325': (4, len(lossless))}))
bad_tile = lossless_tile(64, 48)
(dest/'wrong-frame.dng').write_bytes(dng(payload=bad_tile, **tiles,
        **{'259': (3, 7), '325': (4, len(bad_tile))}))

nef_maker = b'Nikon\0\x02\0\0\0' + struct.pack('>2sHI', b'MM', 42, 8)
nef_maker += encoded_ifd({12: (11, 1.7, 1.4)}, 8, 32, '>')
(dest/'synthetic.nef').write_bytes(packed_bayer('>', b'NIKON CORPORATION\0', b'NIKON D7000\0',
        12, pack_msb(12), nef_maker, (0, 1, 1, 2), 6))
pef_maker = b'PENTAX \0MM' + encoded_ifd({0x0201: (3, 400, 256, 256, 350)}, 10, 32, '>')
pef_raster = b''.join(struct.pack('>H', value >> 2) for value, in struct.iter_unpack('<H', raster))
(dest/'synthetic.pef').write_bytes(packed_bayer('>', b'PENTAX\0', b'PENTAX K-5\0',
        14, pef_raster, pef_maker, (2, 1, 1, 0), 1))

for name, changes in [('cycle', {'330':(4,8)}), ('huge', {'256':(4,0xffffffff)}),
                      ('outside', {'273':(4,0xfffffff0)}), ('short', {'279':(4,16)}),
                      ('crop', {'50720':(4,1300,790)}), ('jpeg', {'259':(3,7)}),
                      ('black', {'50714':(3,65535)}), ('planes', {'50710':(1,1,2,0)}),
                      ('phase', {'50829':(4,9,6,792,1306)})]:
    (dest/(name+'.dng')).write_bytes(dng(**changes))
Image.new('RGB', (64, 48), 'red').save(dest/'plain.tiff')
Image.new('RGB', (64, 48), 'red').save(dest/'ordinary.jpg')
(dest/'mislabeled.arw').write_bytes((dest/'plain.tiff').read_bytes())
night = Image.new('RGB', (1024, 576), (4,5,7))
ImageDraw.Draw(night).ellipse((503,279,521,297), fill=(255,250,234))
night.save(dest/'night.png')
for path in sorted(dest.iterdir()):
    if path.suffix in ('.dng', '.tiff', '.arw', '.png', '.nef', '.pef'):
        print(hashlib.sha256(path.read_bytes()).hexdigest(), path.name)
