"""Import the first Charge Blade from a locally supplied, readable MH4U USA image."""
import argparse
import struct
import zlib
from pathlib import Path


def weapon(image, archive):
    def read(offset, size):
        image.seek(offset)
        return image.read(size)

    def word(offset):
        return int.from_bytes(read(offset, 4), 'little')

    part = word(0x120) * 512
    rom = part + word(part + 0x1b0) * 512
    if read(rom, 4) != b'IVFC':
        raise ValueError("Expected directly readable RomFS")
    level = rom + 0x1000
    dirs, files, data = [level + word(level + k) for k in (12, 28, 36)]
    i = word(dirs + 8)
    while i != 0xffffffff:
        p = dirs + i
        if read(p + 24, word(p + 20)).decode('utf-16le') == 'data':
            break
        i = word(p + 4)
    else:
        raise ValueError("Missing data directory")
    i = word(p + 12)
    while i != 0xffffffff:
        p = files + i
        if read(p + 32, word(p + 28)).decode('utf-16le') == archive:
            break
        i = word(p + 4)
    else:
        raise ValueError(f"Missing {archive}")
    arc = data + struct.unpack('<Q', read(p + 8, 8))[0]
    for j in range(word(arc + 6) & 65535):
        name, _, n, _, start = struct.unpack('<64s4I', read(arc + 12 + j * 80, 80))
        stem = name.rstrip(b'\0').split(b'\\')[-1]
        if stem in (b'gaxe001_BM', b'blade001', b'sld001', b'wg14', b'w14'):
            blob = zlib.decompress(read(arc + start, n))
            if blob[:3] in (b'MOD', b'TEX', b'LMT'):
                yield stem, blob


def texture(tex):
    """Decode 128x256 ETC1A4 (opaque material), four little-endian blocks per PICA tile."""
    if len(tex) != 43552 or tex[13] != 12:
        raise ValueError("Unsupported texture layout")
    steps = [(2, 8), (5, 17), (9, 29), (13, 42), (18, 60),
             (24, 80), (33, 106), (47, 183)]
    rgba = bytearray(128 * 256 * 4)
    for i, (block,) in enumerate(struct.iter_unpack('<8xQ', tex[32:32800])):
        x = (i // 4 % 16) * 8 + (i & 1) * 4
        y = (i // 64) * 8 + (i & 2) * 2
        colors = [[], []]
        for shift in (56, 48, 40):
            c = (block >> shift) & 255
            if block & (1 << 33):
                a = c >> 3
                b = a + ((c & 7) ^ 4) - 4
                colors[0].append(a * 8 + (a >> 2))
                colors[1].append(b * 8 + (b >> 2))
            else:
                colors[0].append((c >> 4) * 17)
                colors[1].append((c & 15) * 17)
        for k in range(16):
            dx, dy = divmod(k, 4)
            half = (dy if block & (1 << 32) else dx) >> 1
            table = (block >> (37 - 3 * half)) & 7
            delta = steps[table][(block >> k) & 1]
            if block & (1 << (k + 16)):
                delta = -delta
            pos = ((y + dy) * 128 + x + dx) * 4
            for j, base in enumerate(colors[half]):
                rgba[pos + j] = min(255, max(0, base + delta))
            rgba[pos + 3] = 255
    return rgba


def triangles(model, groups):
    table, vertices, indices = struct.unpack_from('<3I', model, 52)
    low = struct.unpack_from('<3f', model, 80)
    span = struct.unpack_from('<f', model, 104)[0] - low[2]
    for group in groups:
        p = table + group * 48
        first, offset, layout, start, count = struct.unpack_from('<5I', model, p + 12)
        if layout != 0xd6784014 or model[p + 10] != 28:
            raise ValueError("Unsupported vertex format")
        strip = struct.unpack_from(f'<{count}H', model, indices + start * 2)
        for i in range(count - 2):
            a, b, c = strip[i:i + 3]
            if len({a, b, c}) < 3 or 65535 in (a, b, c):
                continue
            tri = []
            for idx in ((b, a, c) if i & 1 else (a, b, c)):
                x, y, z, u, v, bone = struct.unpack_from(
                    '<3f4x2fB', model, vertices + offset + idx * 28)
                tri.append((x * span + low[0], z * span + low[2],
                            -y * span - low[1], u * 128, (1 - v) * 256, bone))
            if len({v[:3] for v in tri}) == 3:
                yield tri


def motion_frames(motion, clip):
    """Decode the root and mirrored panel translations in wg14 LMT v67."""
    if motion[:6] != b'LMT\0C\0':
        raise ValueError('Unsupported weapon motion')
    header, = struct.unpack_from('<I', motion, 8 + clip * 4)
    tracks, count, frames = struct.unpack_from('<3I', motion, header)
    curves = {}
    for i in range(count):
        fmt, kind, _, bone, _, size, start, *_, bounds = struct.unpack_from(
            '<4BfII4fI', motion, tracks + 36 * i)
        if kind != 1 or bone not in (0, 1, 2):
            continue
        if fmt != 5 or size % 4 or not 2 <= frames <= 256:
            raise ValueError('Unexpected translation track')
        limits = struct.unpack_from('<8f', motion, bounds)
        keys = []
        for x, y, z, duration in struct.iter_unpack('<4B', motion[start:start + size]):
            # This codec reserves eight values at either end of the byte range.
            point = tuple(limits[j + 4] + limits[j] * (q - 8) / 240
                          for j, q in enumerate((x, y, z)))
            keys.append((point, duration))
        samples = []
        for (a, length), (b, _) in zip(keys, keys[1:]):
            for k in range(length):
                samples.append(tuple(v + (w - v) * k / length for v, w in zip(a, b)))
        samples.append(keys[-1][0])
        if len(samples) != frames:
            raise ValueError('Incorrect translation track length')
        curves[bone] = samples
    for root, left, right in zip(curves[0], curves[1], curves[2]):
        if abs(left[0] + right[0]) > 0.2 or abs(left[2] - right[2]) > 0.2:
            raise ValueError('Panel motion is not symmetric')
        yield root[2], -root[1], (right[0] - left[0]) / 2, right[2]


def rotations(motion, clip):
    """Read v67 local joint rotation keys, preserving short-arc interpolation."""
    header, = struct.unpack_from('<I', motion, 8 + 4 * clip)
    start, count, frames = struct.unpack_from('<3I', motion, header)
    joints = {}
    for i in range(count):
        fmt, kind, _, bone, _, size, offset, *reference, bounds = struct.unpack_from(
            '<4BfII4fI', motion, start + 36 * i)
        if kind != 0:
            continue
        if fmt not in (6, 7, 11, 12):
            raise ValueError('Unsupported joint rotation')
        if bounds:
            limits = struct.unpack_from('<8f', motion, bounds)
        stride = 8 if fmt == 6 else 4
        keys = []
        for p in range(offset, offset + size, stride):
            raw = int.from_bytes(motion[p:p + stride], 'little')
            if fmt == 6:
                q = [(((raw >> shift) & 16383) ^ 8192) - 8192
                     for shift in (42, 28, 14, 0)]
                length = raw >> 56
            else:
                q = [0.] * 4
                axes = range(4) if fmt == 7 else (3, fmt - 11)
                bits = 7 if fmt == 7 else 14
                for j, axis in enumerate(axes):
                    value = (raw >> (28 - bits * (j + 1))) & ((1 << bits) - 1)
                    q[axis] = limits[4 + axis] + limits[axis] * (value - 8) / ((1 << bits) - 16)
                length = raw >> 28
            norm = sum(x*x for x in q) ** 0.5
            q = [v / norm for v in q]
            if not keys and abs(sum(x*y for x, y in zip(q, reference))) < 0.999:
                raise ValueError(f'Unexpected first key {clip}/{bone}')
            if keys and sum(x*y for x, y in zip(q, keys[-1][0])) < 0:
                q = [-x for x in q]
            keys.append((q, length))
        curve = []
        for (a, length), (b, _) in zip(keys, keys[1:]):
            for k in range(length):
                q = [x + (y-x)*k/length for x, y in zip(a, b)]
                norm = sum(x*x for x in q) ** 0.5
                curve.append(tuple(x/norm for x in q))
        curve.append(tuple(keys[-1][0]))
        if len(curve) != frames:
            raise ValueError(f'Unexpected joint duration {clip}/{bone}')
        joints[bone] = curve
    return joints


# Parent and pivot in the PSP hunter's neutral pose. Slot 13 is the waist.
RIG = [
    (-1, (0, 0, 0)), (0, (0, 0, 0)), (1, (0, 12, 0)),
    (2, (0, 43, 0)), (3, (0, 50, 0)),
    (2, (6, 37, -3)), (5, (18, 37, -3)), (6, (46, 37, -3)), (7, (72, 37, -3)),
    (2, (-6, 37, -3)), (9, (-18, 37, -3)), (10, (-46, 37, -3)), (11, (-72, 37, -3)),
    (0, (0, 0, 0)),
    (0, (10, -8, 0)), (14, (10, -56, 0)), (15, (10, -94, 0)),
    (0, (-10, -8, 0)), (17, (-10, -56, 0)), (18, (-10, -94, 0)),
]


def hunter_frames(motion, clip):
    curves = rotations(motion, clip)
    for frame in range(len(curves[0])):
        matrices = []
        for bone, (parent, pivot) in enumerate(RIG):
            x, y, z, w = curves[bone][frame] if bone != 13 else (0, 0, 0, 1)
            local = [(1-2*(y*y+z*z), 2*(x*y-z*w), 2*(x*z+y*w)),
                     (2*(x*y+z*w), 1-2*(x*x+z*z), 2*(y*z-x*w)),
                     (2*(x*z-y*w), 2*(y*z+x*w), 1-2*(x*x+y*y))]
            if parent == -1:
                matrices.append([list(row) + [0.] for row in local])
                continue
            rows = []
            for row in matrices[parent]:
                axis = [sum(a*b for a, b in zip(row, col)) for col in zip(*local)]
                shift = row[3] + sum((a-b)*c for a, b, c in zip(row, axis, pivot))
                rows.append(axis + [shift])
            matrices.append(rows)
        # Keep the lowest foot on the floor. The game owns horizontal travel.
        floor = min(sum(a*b for a, b in zip(matrices[i][1], (side, -104, z, 1)))
                    for i, side in ((16, 10), (19, -10)) for z in (-6, 14))
        for matrix in matrices:
            matrix[1][3] -= floor
            yield struct.pack('<12f', *(v for col in zip(*matrix) for v in col))


def convert(image):
    parts = dict(weapon(image, 'pl_gaxe001.arc'))
    result = bytearray(b'CB06') + texture(parts[b'gaxe001_BM'])
    # The two blade states share the hilt. The shield center doubles as
    # the blade tip in axe mode. Omit shadow geometry and effect cards.
    for label, name, groups in [('hilt', b'blade001', (4,)),
                                ('slider', b'blade001', (5, 10)),
                                ('center', b'sld001', (0,)),
                                ('panels', b'sld001', (1,))]:
        mesh = list(triangles(parts[name], groups))
        print(label, len(mesh), 'triangles')
        result += struct.pack('<I', len(mesh))
        # Match each sliding piece to its extended position. The pommel
        # moves backwards while the cutting edge travels forwards.
        extended = {}
        if label == 'slider':
            for source, target in [(5, 3), (10, 9)]:
                points = {v for t in triangles(parts[name], [target]) for v in t}
                for v in {v for t in triangles(parts[name], [source]) for v in t}:
                    expected = v[1] + (-28 if v[1] < -30 else 32 if v[1] > 0 else 0)
                    extended[v] = min(points, key=lambda q: abs(q[1] - expected))[1]
                    if abs(extended[v] - expected) > 1:
                        raise ValueError('Unmatched blade vertex')
        for tri in mesh:
            for vertex in tri:
                result += struct.pack('<5fBf', *vertex, extended.get(vertex, vertex[1]) - vertex[1])
    animations = dict(weapon(image, 'pl_w14.arc'))
    motion = animations[b'wg14']
    for clip in (16, 6, 12, 13):
        frames = list(motion_frames(motion, clip))
        print('wg14', clip, len(frames), 'frames')
        result += struct.pack('<H', len(frames))
        for frame in frames:
            result += struct.pack('<4f', *frame)
    # Player clips selected by grip transitions, in weapon track order.
    # The thrust reaches its contact pose at frame 70 of 131.
    for clip, start, stop in [(112,0,27), (114,0,17), (139,0,63), (131,65,81),
                              (154,0,39), (140,0,63), (144,0,41), (146,0,41),
                              # Looping sword/axe stances and locomotion, then
                              # guard, loading, sword chains, axe finishers and draw.
                              # Inferred from hand separation and trajectory.
                              (1,0,201), (21,0,205), (4,0,57), (24,0,69),
                              (52,0,15), (118,0,105), (105,0,107), (103,0,83),
                              (107,0,115), (147,0,47), (133,0,161), (134,0,207),
                              (2,0,45), (113,0,27), (120,0,105)]:
        body = b''.join(hunter_frames(animations[b'w14'], clip))[960*start:960*stop]
        result += struct.pack('<H', len(body) // (20 * 48)) + body
    return result


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('image', type=Path)
    args = parser.parse_args()
    with args.image.open('rb') as image:
        data = convert(image)
    dest = Path(__file__).resolve().parents[1] / 'extracted' / 'charge_blade.bin'
    dest.parent.mkdir(exist_ok=True)
    dest.write_bytes(data)
    print('Wrote', dest)
