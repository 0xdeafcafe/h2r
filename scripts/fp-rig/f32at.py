"""f32at.py VA...: the f32 (and u32) stored at each virtual address of the retail XBE image."""
import sys, struct
import os
sys.path.insert(0, os.path.dirname(__file__))
from h2map import XBE
d = open(XBE, 'rb').read()
base = struct.unpack_from('<I', d, 0x104)[0]
nsec, sec_addr = struct.unpack_from('<II', d, 0x11c)
for a in sys.argv[1:]:
    va = int(a, 16)
    for i in range(nsec):
        o = sec_addr - base + i * 0x38
        flags, sva, vsz, raw, rsz = struct.unpack_from('<IIIII', d, o)
        if sva <= va < sva + vsz:
            if va - sva < rsz:
                b = d[raw + va - sva: raw + va - sva + 4]
                print(a, struct.unpack('<f', b)[0], '0x%08x' % struct.unpack('<I', b)[0])
            else:
                print(a, 'bss (zero-initialised; set at run time)')
            break
    else:
        print(a, 'not in an image section')
