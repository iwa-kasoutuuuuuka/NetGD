#!/usr/bin/env python3
"""Size report and static checks of the resident ELF (no LLVM tools needed).

    python check_resident.py target/thumbv7m-none-eabi/release/resident

Prints the allocated sections and the 25 biggest functions, then checks
(exit 1 on a failure):

  * the region: everything loaded lies in 0x80000..0x84000, all 16 KB are
    loaded (the .pad section), the information block "NGRS" is the last 16
    bytes and says layout 0x4000;
  * .ramfunc (the one routine that writes EEFC_FCR, run from SRAM while the
    plane is busy) contains no BL / BLX / B.W out of itself: nothing it runs
    may be fetched from flash;
  * no literal WDT_MR (0x400E1254) anywhere in the image (contract W1: the
    resident never writes it), no literal GPBR2..7 (0x400E1298..0x400E12AC:
    the application's), no literal 0x5A00000B / 0x5A00000C (SGPB / CGPB
    words) and no literal ROM IAP entry (0x00100008).
"""

import struct
import sys

RES_BASE, RES_LEN = 0x80000, 0x4000


def sections(elf):
    shoff = struct.unpack_from("<I", elf, 32)[0]
    shentsize, shnum, shstrndx = struct.unpack_from("<HHH", elf, 46)
    sh = [struct.unpack_from("<10I", elf, shoff + i * shentsize) for i in range(shnum)]
    stroff = sh[shstrndx][4]
    out = []
    for name, typ, flags, addr, off, size, link, info, align, entsize in sh:
        n = elf[stroff + name:elf.index(b"\0", stroff + name)].decode()
        out.append(dict(name=n, type=typ, flags=flags, addr=addr, off=off, size=size, link=link, entsize=entsize))
    return out


def segments(elf):
    phoff = struct.unpack_from("<I", elf, 28)[0]
    phentsize, phnum = struct.unpack_from("<HH", elf, 42)
    for i in range(phnum):
        typ, off, vaddr, paddr, filesz, memsz, flags, align = struct.unpack_from("<8I", elf, phoff + i * phentsize)
        if typ == 1 and filesz:
            yield paddr, elf[off:off + filesz]


def symbols(elf, secs):
    st = next((s for s in secs if s["type"] == 2), None)
    if not st:
        return []
    strs = secs[st["link"]]
    out = []
    for i in range(st["size"] // 16):
        name, value, size, info, other, shndx = struct.unpack_from("<IIIBBH", elf, st["off"] + 16 * i)
        if info & 0xF == 2 and size:  # FUNC
            n = elf[strs["off"] + name:elf.index(b"\0", strs["off"] + name)].decode("utf-8", "replace")
            out.append((size, value & ~1, n))
    return out


def has_branch_out(code, base):
    """32-bit Thumb branches (BL, BLX, B.W) whose target is outside `code`."""
    i, bad = 0, []
    while i + 2 <= len(code):
        hw1 = struct.unpack_from("<H", code, i)[0]
        if hw1 >> 11 in (0b11101, 0b11110, 0b11111) and i + 4 <= len(code):
            hw2 = struct.unpack_from("<H", code, i + 2)[0]
            if hw1 >> 11 == 0b11110 and hw2 & 0x8000:
                op = (hw2 >> 12) & 0b101
                if op in (0b101, 0b100, 0b001):  # BL, BLX, B.W (T4)
                    s = (hw1 >> 10) & 1
                    j1, j2 = (hw2 >> 13) & 1, (hw2 >> 11) & 1
                    i1, i2 = 1 - (j1 ^ s), 1 - (j2 ^ s)
                    imm = (s << 24) | (i1 << 23) | (i2 << 22) | ((hw1 & 0x3FF) << 12) | ((hw2 & 0x7FF) << 1)
                    if s:
                        imm -= 1 << 25
                    tgt = base + i + 4 + imm
                    if not base <= tgt < base + len(code):
                        bad.append((base + i, tgt))
            i += 4
        else:
            i += 2
    return bad


def main(path):
    elf = open(path, "rb").read()
    secs = sections(elf)
    ok = True
    print("section              addr        size")
    for s in secs:
        if s["flags"] & 2 and s["size"]:
            print(f"  {s['name']:<18} {s['addr']:#010x} {s['size']:7}")
    used = sum(s["size"] for s in secs if s["flags"] & 2 and s["name"] in (".vector_table", ".text", ".rodata", ".ramfunc"))
    print(f"code + data used: {used} bytes of {RES_LEN} ({RES_LEN - 16 - used} free before the info block)")
    syms = sorted(symbols(elf, secs), reverse=True)
    print("biggest functions:")
    for size, addr, name in syms[:25]:
        print(f"  {size:6}  {addr:#010x}  {name}")

    img = bytearray(b"\xff" * RES_LEN)
    covered = bytearray(RES_LEN)
    for addr, data in segments(elf):
        if addr >= 0x20000000:
            continue
        if addr < RES_BASE or addr + len(data) > RES_BASE + RES_LEN:
            print(f"FAIL: segment {addr:#x}+{len(data)} outside the resident region")
            ok = False
            continue
        o = addr - RES_BASE
        img[o:o + len(data)] = data
        covered[o:o + len(data)] = b"\x01" * len(data)
    if not all(covered):
        print("FAIL: the ELF does not load the whole 16 KB region")
        ok = False
    info = img[RES_LEN - 16:]
    w1 = struct.unpack_from("<I", info, 4)[0]
    if info[:4] != b"NGRS" or (w1 >> 16) << 8 != RES_LEN:
        print(f"FAIL: information block {bytes(info).hex()}")
        ok = False
    else:
        print(f"info block: gen {w1 & 0xFF} flags {(w1 >> 8) & 0xFF:#04x} layout {(w1 >> 16) << 8:#x} "
              f"version {struct.unpack_from('<I', info, 8)[0]:#08x} crc {struct.unpack_from('<I', info, 12)[0]:#010x}")

    rf = next((s for s in secs if s["name"] == ".ramfunc"), None)
    if not rf or not rf["size"]:
        print("FAIL: no .ramfunc")
        ok = False
    else:
        code = elf[rf["off"]:rf["off"] + rf["size"]]
        bad = has_branch_out(code, rf["addr"])
        if bad:
            print("FAIL: .ramfunc branches out of itself: " + ", ".join(f"{a:#x}->{t:#x}" for a, t in bad))
            ok = False
        else:
            print(f".ramfunc: {rf['size']} bytes, no branch out of SRAM")

    words = {struct.unpack_from("<I", img, i)[0] for i in range(0, RES_LEN - 3, 2)}
    forbidden = {0x400E1254: "WDT_MR", 0x5A00000B: "SGPB 0", 0x5A00000C: "CGPB 0", 0x00100008: "ROM IAP"}
    forbidden.update({0x400E1290 + 4 * n: f"GPBR{n}" for n in range(2, 8)})
    for v, name in forbidden.items():
        if v in words:
            print(f"FAIL: literal {v:#010x} ({name}) in the image")
            ok = False
    print("OK" if ok else "FAILED")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1]))
