"""Re-attach class-level generic Signature attributes (dropped by Enjarify) from the dex files."""
import sys, zipfile, struct

def uleb(b, i):
    r = s = 0
    while True:
        c = b[i]; i += 1; r |= (c & 0x7f) << s; s += 7
        if not c & 0x80: return r, i

def dex_signatures(d):
    u32 = lambda o: struct.unpack_from('<I', d, o)[0]
    sid_off, tid_off, cd_n, cd_off = u32(0x3c), u32(0x44), u32(0x60), u32(0x64)
    def string(i):
        o = u32(sid_off + 4 * i); _, o = uleb(d, o); e = d.index(b'\0', o)
        return d[o:e].decode('utf-8', 'replace')
    typ = lambda i: string(u32(tid_off + 4 * i))
    out = {}
    for n in range(cd_n):
        c = cd_off + 32 * n
        cls, ann = u32(c), u32(c + 20)
        if not ann: continue
        cann = u32(ann)
        if not cann: continue
        size = u32(cann)
        for k in range(size):
            ao = u32(cann + 4 + 4 * k)
            p = ao + 1  # visibility
            t, p = uleb(d, p)
            if typ(t) != 'Ldalvik/annotation/Signature;': continue
            cnt, p = uleb(d, p)
            for _ in range(cnt):
                nm, p = uleb(d, p)
                hdr = d[p]; p += 1; vt, va = hdr & 0x1f, hdr >> 5
                if vt != 0x1c: continue
                alen, p = uleb(d, p); parts = []
                for _ in range(alen):
                    h = d[p]; p += 1; arg = h >> 5
                    idx = int.from_bytes(d[p:p + arg + 1], 'little'); p += arg + 1
                    parts.append(string(idx))
                name = typ(cls)[1:-1]
                out[name] = ''.join(parts)
    return out

def patch(cf, sig):
    b = bytearray(cf); i = 8
    cp_n = struct.unpack_from('>H', b, i)[0]; i += 2
    k = 1
    while k < cp_n:
        t = b[i]; i += 1
        if t == 1: i += 2 + struct.unpack_from('>H', b, i)[0]
        elif t in (3, 4, 9, 10, 11, 12, 17, 18): i += 4
        elif t in (5, 6): i += 8; k += 1
        elif t in (7, 8, 16, 19, 20): i += 2
        elif t == 15: i += 3
        else: raise ValueError(t)
        k += 1
    cp_end = i
    i += 6
    ic = struct.unpack_from('>H', b, i)[0]; i += 2 + 2 * ic
    for _ in range(2):  # fields, methods
        n = struct.unpack_from('>H', b, i)[0]; i += 2
        for _ in range(n):
            i += 6; ac = struct.unpack_from('>H', b, i)[0]; i += 2
            for _ in range(ac):
                i += 2; ln = struct.unpack_from('>I', b, i)[0]; i += 4 + ln
    attrs_off = i
    ac = struct.unpack_from('>H', b, attrs_off)[0]
    s1, s2 = b'Signature', sig.encode()
    new_cp = b'\x01' + struct.pack('>H', len(s1)) + s1 + b'\x01' + struct.pack('>H', len(s2)) + s2
    name_idx, sig_idx = cp_n, cp_n + 1
    attr = struct.pack('>HIH', name_idx, 2, sig_idx)
    b[attrs_off:attrs_off + 2] = struct.pack('>H', ac + 1)
    b += attr  # class attributes are last in the file
    b[cp_end:cp_end] = new_cp
    struct.pack_into('>H', b, 8, cp_n + 2)
    return bytes(b)

def main(apk, jar_in, jar_out):
    sigs = {}
    with zipfile.ZipFile(apk) as z:
        for n in z.namelist():
            if n.endswith('.dex') and '/' not in n: sigs.update(dex_signatures(z.read(n)))
    done = 0
    with zipfile.ZipFile(jar_in) as zi, zipfile.ZipFile(jar_out, 'w', zipfile.ZIP_DEFLATED) as zo:
        for it in zi.infolist():
            data = zi.read(it.filename)
            if it.filename.endswith('.class'):
                s = sigs.get(it.filename[:-6])
                if s: data = patch(data, s); done += 1
            zo.writestr(it.filename, data)
        have = set(zi.namelist())
        with zipfile.ZipFile(apk) as za:
            for n in za.namelist():
                if n.endswith('/') or n.endswith('.dex') or n.startswith('META-INF/') or n in have or n == 'AndroidManifest.xml': continue
                zo.writestr(n, za.read(n))
    print(f'{len(sigs)} signatures in dex, {done} classes patched')

main(*sys.argv[1:4])
