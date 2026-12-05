#!/usr/bin/env python3
"""The CD_READ cases tools/cdvar runs against mksdcard's `--set cdvar` images (LOG R224), with what a drive
should answer: the bytes' length and CRC-32, or the sense of a refusal.

    python mksdcard.py OUT --set cdvar
    python cdvar_cases.py OUT/NETGD-PROBE-MANIFEST.json -o ../cdvar/cases.h

The model below is written from the GD-ROM packet format and the stock GDEMU 6.0 records (LOG R119 / R120 /
R144 / R174-R181), not from the firmware: it rebuilds every sector with mksdcard's generators. Where stock was
never measured the expectation is NetGD's choice; `note` says which (`stock` / `spec`).

Byte 1 of CD_READ: bit 0 = MSF addressing, bits 3..1 = expected type (0 any, 1 CD-DA, 2 Mode 1, 3 Mode 2
without form, 4 Form 1, 5 Form 2), bits 7..4 = data select (1 whole sector, 2 data, 4 subheader, 8 header).
"""
import argparse
import json
import os
import sys
import zlib

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import mksdcard as m  # noqa: E402

ILLEGAL = 5
ASC_RANGE, ASC_FIELD, ASC_MODE = 0x21, 0x24, 0x64
AUDIO, MODE1, MODE2 = 0, 1, 2


def track_mode(t):
    if t['form'] == 'audio_2352':
        return AUDIO
    return MODE2 if t['form'].startswith('cdi_xa') else MODE1


def raw_sector(t, lba):
    """The 2352 bytes of the sector at `lba` (inside the track's stored sectors, a CDI's postgap included)."""
    form = t['form']
    if form == 'audio_2352':
        return m.audio_sector(lba)
    n = lba - t['start_lba']
    if form.startswith('cdi_xa'):
        st = m.FORM2_GAP if n >= t['sector_count'] else m.stored_sector(t, lba)
        return m.SYNC + m.msf_bytes(lba) + b'\x02' + st
    if n >= t['sector_count']:
        return bytes(2352)                       # a Mode 1 CDI's postgap: zero sectors
    return m.raw_mode1(lba, m._user(t, lba))


def layout(fl, mode, ssz, form2):
    """(off, end) in the raw sector, or None when the select does not exist there / is not stored."""
    sel, ty = fl >> 4, (fl >> 1) & 7
    head, subh, data = bool(sel & 8), bool(sel & 4), bool(sel & 2)
    if sel == 1:
        r = (0, 2352)
    elif sel & 1 or sel == 0:
        return None
    elif mode == AUDIO:
        if sel != 2:
            return None
        r = (0, 2352)
    elif mode == MODE1:
        if subh:
            return None
        r = (12 if head else 16, 2064 if data else 16)
    elif ty == 3:
        r = (12 if head else 16, 2352 if data else 24 if subh else 16)
    else:
        if head and data and not subh:
            return None
        d = 2324 if ty == 5 or (ty == 0 and form2) else 2048
        r = (12 if head else 16 if subh else 24, 24 + d if data else 24 if subh else 16)
    if ssz == 2048:
        d0 = 24 if mode == MODE2 else 16
        if mode == AUDIO or r[0] < 12 or r[1] > d0 + 2048:
            return None
    if ssz == 2336 and mode != MODE2:
        return None
    return r


def type_fits(ty, mode):
    return ty == 0 or (ty == 1 and mode == AUDIO) or (ty == 2 and mode == MODE1) or (ty in (3, 4, 5) and mode == MODE2)


def expect(tracks, cdb):
    """('ok', bytes) or ('check', key, asc, ascq)."""
    fl = cdb[1]
    fad = cdb[2] * 4500 + cdb[3] * 75 + cdb[4] if fl & 1 else cdb[2] << 16 | cdb[3] << 8 | cdb[4]
    cnt = cdb[6] << 8 | cdb[7] if cdb[0] == 0x31 else cdb[8] << 16 | cdb[9] << 8 | cdb[10]
    if cnt == 0:
        return ('ok', b'')
    sel, ty = fl >> 4, (fl >> 1) & 7
    if sel == 0 or (sel & 1 and sel != 1) or ty > 5:
        return ('check', ILLEGAL, ASC_FIELD, 0)
    tr = None
    for t in tracks:                             # the track whose sectors hold the start ...
        s = t['start_lba'] + 150
        if s <= fad < s + t['parsed_sector_count']:
            tr = t
    if tr is None:                               # ... else the next one, from its pregap
        for t in tracks:
            s = t['start_lba'] + 150
            if s > fad:
                tr = t if s - fad <= 150 else None
                break
    if tr is None or fad + cnt > tr['start_lba'] + 150 + tr['parsed_sector_count']:
        return ('check', ILLEGAL, ASC_RANGE, 0)
    mode, ssz, start = track_mode(tr), tr['sector_size'], tr['start_lba'] + 150
    if not type_fits(ty, mode):
        return ('check', ILLEGAL, ASC_MODE, 0)
    if layout(fl, mode, ssz, False) is None:
        return ('check', ILLEGAL, ASC_MODE if mode == AUDIO and sel == 2 else ASC_FIELD, 0)
    zeros = min(max(start - fad, 0), cnt)
    by_form = ty == 0 and mode == MODE2 and ssz != 2048 and sel & 2
    # an untyped read of a Mode 2 track: the first data sector's form (NetGD: for the whole read)
    form2 = bool(by_form and zeros < cnt and raw_sector(tr, fad + zeros - 150)[18] & 0x20)
    off, end = layout(fl, mode, ssz, form2)
    zoff, zend = layout(fl, mode, ssz, True) if by_form else (off, end)      # R181: 2324 on a CDI's Mode 2 track
    out = bytes(zend - zoff) * zeros
    for f in range(fad + zeros, fad + cnt):
        out += raw_sector(tr, f - 150)[off:end]
    return ('ok', out)


# ---- the cases ---------------------------------------------------------------------------------------------

def cd_read(fl, fad, cnt, op=0x30):
    if fl & 1:
        a = (fad // 4500, fad // 75 % 60, fad % 75)
    else:
        a = (fad >> 16 & 0xFF, fad >> 8 & 0xFF, fad & 0xFF)
    if op == 0x31:
        nxt = fad + cnt
        return bytes((op, fl) + a + (0, cnt >> 8, cnt & 0xFF, nxt >> 16 & 0xFF, nxt >> 8 & 0xFF, nxt & 0xFF, 0))
    return bytes((op, fl) + a + (0, 0, 0, cnt >> 16, cnt >> 8 & 0xFF, cnt & 0xFF, 0))


def cases(images):
    """images: {20: tracks, 21: tracks}. Yields (name, img, dma, cdb, note)."""
    g, c = images[20], images[21]
    g1, ga, g3, g4 = (t['start_lba'] + 150 for t in g)
    ca, cx = (t['start_lba'] + 150 for t in c)
    f2 = cx + c[1]['form2'][0]
    post = cx + c[1]['sector_count']
    P, D = 0, 1
    return [
        # --- GDI: the reads served before (the reference) and longer PIO reads
        ('G_PLAIN_1', 20, P, cd_read(0x24, g3, 1), 'stock'),
        ('G_PLAIN_16', 20, P, cd_read(0x24, g3, 16), 'stock'),
        ('G_PIO_17', 20, P, cd_read(0x24, g3, 17), 'stock'),
        ('G_PIO_64', 20, P, cd_read(0x24, g3 + 100, 64), 'stock'),
        ('G_PIO_200', 20, P, cd_read(0x20, g3, 200), 'stock'),
        ('G_DMA_64', 20, D, cd_read(0x24, g3 + 100, 64), 'stock'),
        # --- MSF addressing, CD_READ2
        ('G_MSF_PIO', 20, P, cd_read(0x25, g3 + 7, 4), 'spec'),
        ('G_MSF_DMA', 20, D, cd_read(0x25, g3 + 7, 4), 'spec'),
        ('G_READ2', 20, P, cd_read(0x24, g3 + 20, 4, op=0x31), 'spec'),
        # --- whole sectors (0x10): stock answers 2352 (R119)
        ('G_RAW_PIO_1', 20, P, cd_read(0x10, g3, 1), 'stock'),
        ('G_RAW_PIO_5', 20, P, cd_read(0x10, g3 + 50, 5), 'stock'),
        ('G_RAW_DMA_2', 20, D, cd_read(0x10, g3, 2), 'stock'),
        ('G_RAW_DMA_1', 20, D, cd_read(0x10, g3 + 3, 1), 'stock'),
        ('G_RAW_DMA_7', 20, D, cd_read(0x10, g3 + 8, 7), 'stock'),
        ('G_RAW_DMA_16', 20, D, cd_read(0x10, g3 + 30, 16), 'stock'),
        # --- header, header + data (Mode 1)
        ('G_HEAD_8', 20, P, cd_read(0x84, g3 + 70, 8), 'spec'),
        ('G_HEAD_DATA', 20, P, cd_read(0xA4, g3 + 70, 3), 'spec'),
        ('G_HEAD_DATA_DMA', 20, D, cd_read(0xA4, g3 + 80, 8), 'spec'),
        ('G_SUBH_M1', 20, P, cd_read(0x44, g3, 1), 'spec'),
        ('G_FORM1_M1', 20, P, cd_read(0x28, g3, 1), 'stock'),
        # --- the audio track: untyped / whole 2352 (R144), typed 5/64/00
        ('G_AUD_PIO', 20, P, cd_read(0x20, ga + 5, 2), 'stock'),
        ('G_AUD_RAW_DMA', 20, D, cd_read(0x10, ga + 5, 2), 'stock'),
        ('G_AUD_M1', 20, P, cd_read(0x24, ga + 5, 1), 'stock'),
        # --- a track stored 2048 bytes a sector: data, a made-up header, no whole sector
        ('G_2048_PLAIN', 20, P, cd_read(0x24, g4, 4), 'stock'),
        ('G_2048_HEAD_DATA', 20, P, cd_read(0xA4, g4 + 9, 2), 'spec'),
        ('G_2048_RAW', 20, P, cd_read(0x10, g4, 1), 'spec'),
        # --- pregap starts: zeros, then the track (R176 / R179); a gap is 5/21/00
        ('G_PRE_T1', 20, P, cd_read(0x20, g1 - 10, 16), 'stock'),
        ('G_PRE_T3_DMA', 20, D, cd_read(0x24, g3 - 10, 16), 'stock'),
        ('G_PRE_AUD', 20, P, cd_read(0x20, ga - 6, 8), 'stock'),
        ('G_PRE_ONLY', 20, P, cd_read(0x20, g3 - 150, 3), 'stock'),
        ('G_GAP', 20, P, cd_read(0x20, 23328, 1), 'stock'),
        # --- CDI: the reads served before
        ('C_PLAIN_16', 21, P, cd_read(0x28, cx, 16), 'stock'),
        ('C_PIO_32', 21, P, cd_read(0x28, cx, 32), 'stock'),
        ('C_DMA_32', 21, D, cd_read(0x28, cx, 32), 'stock'),
        ('C_ANY_F1_PIO', 21, P, cd_read(0x20, cx + 4, 4), 'stock'),
        ('C_ANY_F1_DMA', 21, D, cd_read(0x20, cx + 4, 16), 'stock'),
        ('C_MODE1', 21, P, cd_read(0x24, cx, 1), 'stock'),
        # --- Form 2 sectors: untyped 2324 each (R120), typed Form 2
        ('C_ANY_F2_PIO', 21, P, cd_read(0x20, f2, 4), 'stock'),
        ('C_ANY_F2_DMA', 21, D, cd_read(0x20, f2 + 4, 3), 'stock'),
        ('C_F2_PIO', 21, P, cd_read(0x2A, f2 + 8, 2), 'spec'),
        ('C_F2_DMA', 21, D, cd_read(0x2A, f2 + 8, 8), 'spec'),
        ('C_POSTGAP', 21, P, cd_read(0x20, post + 1, 1), 'stock'),
        # --- whole sectors (stock R119: sync + header made up in front of the 2336 stored bytes)
        ('C_RAW_PIO', 21, P, cd_read(0x10, cx, 3), 'stock'),
        ('C_RAW_DMA', 21, D, cd_read(0x10, f2 - 2, 4), 'stock'),
        # --- subheader / header selects
        ('C_SUBH_8', 21, P, cd_read(0x48, f2 - 4, 8), 'spec'),
        ('C_SUBH_DATA_F1', 21, P, cd_read(0x68, cx + 10, 2), 'spec'),
        ('C_SUBH_DATA_F2', 21, P, cd_read(0x6A, f2, 2), 'spec'),
        ('C_ALL_F1', 21, P, cd_read(0xE8, cx + 10, 1), 'spec'),
        ('C_HEAD_SUBH', 21, P, cd_read(0xC8, f2 - 2, 4), 'spec'),
        ('C_HEAD_SUBH_DMA', 21, D, cd_read(0xC8, f2 - 2, 4), 'spec'),
        ('C_HEAD_DATA', 21, P, cd_read(0xA8, cx, 1), 'spec'),
        ('C_M2_2340', 21, P, cd_read(0xE6, f2 - 1, 2), 'spec'),
        ('C_M2_2336_DMA', 21, D, cd_read(0x26, f2 - 1, 2), 'spec'),
        # --- pregap of the Mode 2 track: untyped 2324-byte zeros then 2048 (stock XPRE2), typed 2048
        ('C_PRE_ANY', 21, P, cd_read(0x20, cx - 10, 16), 'stock'),
        ('C_PRE_F1_DMA', 21, D, cd_read(0x28, cx - 10, 16), 'spec'),
        ('C_AUD', 21, P, cd_read(0x20, ca, 1), 'stock'),
        ('C_MSF', 21, P, cd_read(0x29, cx + 3, 2), 'spec'),
    ]


# DMA reads of the forms new in R224 run last, after every other case of both images (tools/cdvar's passes 1
# and 2): a drive that stops on one of them loses nothing else. The last four (pass 2) are not a multiple of
# 32 bytes (the padded tail; refused 5/24/00 by a NETGD_CDRD_PAD=0 firmware).
LATE = ('G_HEAD_DATA_DMA', 'C_F2_DMA', 'C_M2_2336_DMA', 'G_RAW_DMA_1', 'G_RAW_DMA_7', 'C_ANY_F2_DMA', 'C_HEAD_SUBH_DMA')


def load(manifest_path):
    with open(manifest_path) as f:
        man = json.load(f)
    if man.get('set') != 'cdvar':
        raise SystemExit('error: not a --set cdvar manifest')
    return {e['img']: e['tracks'] for e in man['images'].values()}


def table(images):
    rows = []
    cs = cases(images)
    assert all(any(c[0] == n for c in cs) for n in LATE)
    cs = [c for c in cs if c[0] not in LATE] + [c for n in LATE for c in cs if c[0] == n]
    for name, img, dma, cdb, note in cs:
        r = expect(images[img], cdb)
        if r[0] == 'ok':
            rows.append((name, img, dma, cdb, 1, len(r[1]), zlib.crc32(r[1]) & 0xFFFFFFFF, 0, note))
        else:
            rows.append((name, img, dma, cdb, 0, 0, 0, r[1] << 16 | r[2] << 8 | r[3], note))
    return rows


def header(rows):
    o = ['/* Generated by tools/mksdcard/cdvar_cases.py from the `--set cdvar` images (synthetic data). Do not edit. */',
         '/* name, image (20 = GDI, 21 = CDI), 1 = DMA, the packet, 1 = data expected, its bytes, its CRC-32,',
         ' * else the sense (key << 16 | ASC << 8 | ASCQ); then 0 = this kind of read was measured on stock',
         ' * GDEMU 6.0, 1 = it was not (from the packet format); last: the pass it runs in (0, then 1 = DMA of the new forms, then 2 = their padded tails). */',
         'static const cv_case cv_cases[] = {']
    for name, img, dma, cdb, ok, n, crc, sense, note in rows:
        o.append('    {"%s", %d, %d, {%s}, %d, %uu, 0x%08xu, 0x%06xu, %d, %d},' % (
            name, img, dma, ', '.join('0x%02x' % b for b in cdb), ok, n, crc, sense, 0 if note == 'stock' else 1,
            0 if name not in LATE else 2 if name in LATE[-4:] else 1))
    o.append('};')
    return '\n'.join(o) + '\n'


def main(argv=None):
    ap = argparse.ArgumentParser(description='Expected answers of the tools/cdvar cases')
    ap.add_argument('manifest')
    ap.add_argument('-o', '--out', help='write cases.h here (default: print the table)')
    a = ap.parse_args(argv)
    rows = table(load(a.manifest))
    if a.out:
        with open(a.out, 'w', newline='\n') as f:
            f.write(header(rows))
        print('%d cases -> %s' % (len(rows), a.out))
    else:
        for name, img, dma, cdb, ok, n, crc, sense, note in rows:
            print('%-18s img=%d %s %s  %s  [%s]' % (name, img, 'dma' if dma else 'pio', cdb.hex(),
                                                    'len=%d crc=%08x' % (n, crc) if ok else 'sense=%06x' % sense, note))
    return 0


if __name__ == '__main__':
    sys.exit(main())
