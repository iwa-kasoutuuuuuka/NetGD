#!/usr/bin/env python3
"""mksdcard: build the test SD card used to probe a stock GDEMU with tools/gdprobe.

    python mksdcard.py OUTDIR [--menu DIR_01] [--dcload disc.cdi] [--small] [--force]
    python mksdcard.py OUTDIR --set variants [--only 11] [--small] [--force]

Creates OUTDIR/01 .. 07 (see docs/research/stock-gdemu-flow.md, section 3) and
OUTDIR/NETGD-PROBE-MANIFEST.json. Python 3 standard library only. Output is
deterministic: the same arguments give the same bytes.

Images generated here (all synthetic, no copyrighted content, they do not boot):
  03  GD-ROM GDI : track01 data (LBA 0), track02 audio (756), track03 data (45000, IP.BIN header)
  04  CDI        : session 1 = one audio track, session 2 = one data track (MIL-CD "audio/data")
  05  CDI        : session 1 = two audio tracks, session 2 = one data track
  06  GDI        : like 03 with three audio tracks in the low-density area, data track05 at 45000
  10  CDI        : like 04 (one audio track, then a data session) but the data track is Mode 1 stored as
                   2352-byte raw sectors (DiscJuggler track mode 1, read mode 2), not mkdcdisc's Mode 2 Form 1
                   (--set variants only; LOG R137 g)
  11  CDI        : audio only: one session with two audio tracks, no data track (--set variants only;
                   R148: the disc-format nibble of REQ_STAT / SECNR for an audio-only CDI)

Data sectors
  Each 2048-byte user-data block starts with the ASCII tag
  "NETGD-PROBE img=03 trk=3 lba=00045000 " followed by bytes from SHAKE-128 seeded by
  (img, trk, lba). In the first sector of a track that carries an IP.BIN header (the
  data track of 03/06, the session-2 data track of 04/05) the 256-byte IP.BIN header sits at
  offset 0 and the tag moves to offset 0x100.
  GDI data tracks are raw 2352-byte Mode 1 sectors (sync, header, data, EDC, P/Q ECC; ECMA-130).
  CDI data tracks are 2336-byte Mode 2 Form 1 sectors (subheader, data, EDC, ECC), as mkdcdisc writes them.
  the variant image 10 stores 2352-byte raw Mode 1 sectors instead (identical to the GDI data sectors).
  Audio sectors: 2352 bytes of 16-bit stereo PCM, a quiet sawtooth; the first stereo frame
  of each sector is (left = lba & 0xFFFF, right = lba >> 16).

CDI layout: this follows mkdcdisc (https://gitlab.com/simulant/mkdcdisc, MIT:
src/disc_image/formats/cdi.c, src/disc_image/disc_image.c, src/disc_layout.cpp,
src/disc_image/raw_sector.c): track data back to back (pregaps stored), then the descriptor,
then a u32 descriptor length. Pregap 150 on every track, 2-sector postgap on data tracks,
audio padded to >= 302 sectors, session length = 4500 lead-in + (6750 | 2250) lead-out +
tracks, descriptor start_lba = sum of earlier session lengths (11702 for one 302-sector
audio track), "CDI v3.5" version word 0x80000006.

Manifest: per track type, LBA range, sector size, file, generation parameters and the CRC-32
of the track data; "sector_crc" tells how gdprobe's HASH lines are reproduced
(tools/gdprobe/compare.py --manifest).
"""
import argparse
import hashlib
import json
import os
import shutil
import struct
import sys
import zlib

VERSION = 1
MANIFEST_NAME = 'NETGD-PROBE-MANIFEST.json'

# ----------------------------------------------------------------------------
# EDC / ECC, sector forms and the CDI writer: tools/netgd-send/netgd_send/cdiwrite.py (shared with netgd's
# CCD / MDS / ISO conversion, LOG R248); the names stay importable from here.
# ----------------------------------------------------------------------------
_SEND_DIR = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), 'netgd-send')
if _SEND_DIR not in sys.path:
    sys.path.insert(0, _SEND_DIR)

from netgd_send import cdiwrite  # noqa: E402
from netgd_send.cdiwrite import (  # noqa: E402,F401
    FORM1_SUBHEADER, FORM2_GAP, FORM2_SUBHEADER, SYNC, add_ecc, bcd, ecc_p, ecc_q, edc, msf_bytes, raw_mode1,
    raw_xa_form1, stored_form1, stored_form2)


# ----------------------------------------------------------------------------
# Deterministic payloads
# ----------------------------------------------------------------------------


def tag(img, trk, lba):
    return ('NETGD-PROBE img=%02d trk=%d lba=%08d ' % (img, trk, lba)).encode('ascii')


def ip_bin_header(product):
    """A minimal 256-byte IP.BIN header: hardware id, maker, device info, areas, peripherals,
    product number, version, date, boot file, company, software name."""
    def f(s, n):
        return s.encode('ascii').ljust(n, b' ')[:n]
    h = (f('SEGA SEGAKATANA ', 16) + f('SEGA ENTERPRISES', 16) + f('0000 GD-ROM1/1', 16) +
         f('JUE', 8) + f('E000F10', 8) + f('T-NETGD', 10) + f('V1.000', 6) + f('20260101', 16) +
         f('1ST_READ.BIN', 16) + f('NETGD', 16) + f(product, 128))
    assert len(h) == 256
    return h


def user_data(img, trk, lba, ip_product=None):
    """The 2048 user bytes of the data sector at `lba` of track `trk` of image `img`."""
    t = tag(img, trk, lba)
    body = hashlib.shake_128(b'netgd-probe %d %d %d' % (img, trk, lba)).digest(2048 - len(t))
    blk = t + body
    if ip_product is not None:
        return ip_bin_header(ip_product) + blk[:2048 - 256]
    return blk


def form2_payload(img, trk, lba):
    """The 2324 payload bytes of the Form 2 sector at `lba` (a 'cdi_xa_mixed_2336' track, LOG R224)."""
    t = ('NETGD-PROBE-F2 img=%02d trk=%d lba=%08d ' % (img, trk, lba)).encode('ascii')
    return t + hashlib.shake_128(b'netgd-probe-f2 %d %d %d' % (img, trk, lba)).digest(2324 - len(t))


def is_form2(track, lba):
    """Is `lba` of a 'cdi_xa_mixed_2336' track one of its Form 2 sectors (track['form2'] = [first, count],
    relative to the track's start)?"""
    first, count = track.get('form2') or (0, 0)
    return first <= lba - track['start_lba'] < first + count


def audio_sector(lba):
    """2352 bytes: 588 stereo 16-bit frames; frame 0 = (lba & 0xFFFF, lba >> 16), then a quiet sawtooth."""
    out = bytearray(2352)
    struct.pack_into('<HH', out, 0, lba & 0xFFFF, (lba >> 16) & 0xFFFF)
    base = lba * 588
    for f in range(1, 588):
        v = (((base + f) * 40) % 4000) - 2000
        struct.pack_into('<hh', out, 4 * f, v, -v)
    return bytes(out)


# ----------------------------------------------------------------------------
# Track description (shared with compare.py --manifest)
# ----------------------------------------------------------------------------
# A manifest track has: number, type ('data'|'audio'), form ('gd_mode1_2352' | 'cdi_xa_form1_2336' |
# 'cdi_mode1_2352' | 'audio_2352'), start_lba, sector_count, sector_size, file, file_offset, img, ip_product (or null).


def _user(track, lba):
    n = lba - track['start_lba']
    return user_data(track['img'], track['number'], lba, track['ip_product'] if n == 0 else None)


def sector_for(track, lba, want):
    """Bytes a drive should return for `lba` of `track` with sector size `want`: (data, None) or (None, reason)."""
    n = lba - track['start_lba']
    if n < 0 or n >= track['sector_count']:
        return None, 'outside track %d' % track['number']
    form = track['form']
    if form == 'audio_2352':
        return (audio_sector(lba), None) if want == 2352 else (None, 'audio track needs ssz 2352')
    if form == 'cdi_xa_mixed_2336' and is_form2(track, lba):
        pay = form2_payload(track['img'], track['number'], lba)
        if want == 2324:
            return pay, None
        if want == 2336:
            return stored_form2(pay), None
        if want == 2352:
            return SYNC + msf_bytes(lba) + b'\x02' + stored_form2(pay), None
        return None, 'Form 2 sector needs ssz 2324 / 2336 / 2352'
    user = _user(track, lba)
    if want == 2048:
        return user, None
    if form == 'gd_mode1_2048':
        return None, 'unsupported ssz %d for %s' % (want, form)
    if form == 'gd_mode1_2352' and want == 2352:
        return raw_mode1(lba, user), None
    if form == 'cdi_mode1_2352' and want == 2352:
        return raw_mode1(lba, user), None
    if form in ('cdi_xa_form1_2336', 'cdi_xa_mixed_2336'):
        if want == 2336:
            return stored_form1(user), None
        if want == 2352:
            return raw_xa_form1(lba, user), None
    return None, 'unsupported ssz %d for %s' % (want, form)


def stored_sector(track, lba):
    """The sector as stored in the track's file."""
    form = track['form']
    if form == 'audio_2352':
        return audio_sector(lba)
    if form == 'cdi_xa_mixed_2336' and is_form2(track, lba):
        return stored_form2(form2_payload(track['img'], track['number'], lba))
    user = _user(track, lba)
    if form == 'gd_mode1_2048':
        return user
    return raw_mode1(lba, user) if form in ('gd_mode1_2352', 'cdi_mode1_2352') else stored_form1(user)


def sector_crc(data):
    """CRC-32 as zlib.crc32 / gdprobe hash.c (poly 0xEDB88320, init and final xor 0xFFFFFFFF)."""
    return zlib.crc32(data) & 0xFFFFFFFF


# ----------------------------------------------------------------------------
# GDI
# ----------------------------------------------------------------------------

def build_gdi(folder, img, spec):
    """spec: list of (type, start_lba, count, ip_product|None). type 'data' = 2352-byte raw Mode 1, 'data2048' =
    the 2048 user bytes only (a .iso track, LOG R224), 'audio'. Returns the manifest entry."""
    os.makedirs(folder, exist_ok=True)
    tracks, lines, files = [], [str(len(spec))], []
    for i, (typ, start, count, ip) in enumerate(spec, 1):
        ssz = 2048 if typ == 'data2048' else 2352
        fname = 'track%02d.%s' % (i, {'data': 'bin', 'data2048': 'iso', 'audio': 'raw'}[typ])
        form = {'data': 'gd_mode1_2352', 'data2048': 'gd_mode1_2048', 'audio': 'audio_2352'}[typ]
        typ = 'audio' if typ == 'audio' else 'data'
        t = {'number': i, 'type': typ, 'form': form,
             'start_lba': start, 'sector_count': count, 'sector_size': ssz, 'file': fname, 'file_offset': 0,
             'img': img, 'ip_product': ip, 'ctrl': 4 if typ == 'data' else 0, 'parsed_sector_count': count}
        crc = 0
        with open(os.path.join(folder, fname), 'wb') as f:
            for n in range(count):
                s = stored_sector(t, start + n)
                crc = zlib.crc32(s, crc)
                f.write(s)
        t['crc32'] = '%08x' % (crc & 0xFFFFFFFF)
        t['bytes'] = count * ssz
        tracks.append(t)
        lines.append('%d %d %d %d %s 0' % (i, start, t['ctrl'], ssz, fname))
        files.append(fname)
    text = '\n'.join(lines) + '\n'
    with open(os.path.join(folder, 'disc.gdi'), 'wb') as f:
        f.write(text.encode('ascii'))
    return {'folder': '%02d' % img, 'format': 'gdi', 'file': 'disc.gdi', 'files': ['disc.gdi'] + files,
            'tracks': tracks, 'gdi_text': text}


def gdi_spec_03(small):
    t1, a, d = (150, 150, 1100) if small else (600, 600, 20000)
    return [('data', 0, t1, None), ('audio', 756, a, None), ('data', 45000, d, 'NETGD PROBE 03')]


def gdi_spec_06(small):
    t1, a, d = (150, 150, 1100) if small else (600, 600, 20000)
    s = [('data', 0, t1, None)]
    lba = 756
    for _ in range(3):
        s.append(('audio', lba, a, None))
        lba += a + 150
    s.append(('data', 45000, d, 'NETGD PROBE 06'))
    return s


# Variant set (--set variants, LOG R121): why does the stock firmware refuse 06?
# 08 = normal low-density area (data + 1 audio) and three tracks in the high-density
#      area (data, audio, data), 5 tracks in all: does the total track count matter?
# 09 = two audio tracks in the low-density area, so the high-density area starts at
#      track 4 (like 06, but 4 tracks in all): does a high-density start other than
#      track 3 matter?
def gdi_spec_08(small):
    t1, a, d = (150, 150, 550) if small else (600, 600, 10000)
    d2 = 45000 + d + 150 + a + 150
    return [('data', 0, t1, None), ('audio', 756, a, None),
            ('data', 45000, d, 'NETGD PROBE 08'), ('audio', 45000 + d + 150, a, None),
            ('data', d2, d, None)]


def gdi_spec_09(small):
    t1, a, d = (150, 150, 1100) if small else (600, 600, 20000)
    return [('data', 0, t1, None), ('audio', 756, a, None), ('audio', 756 + a + 150, a, None),
            ('data', 45000, d, 'NETGD PROBE 09')]


# ----------------------------------------------------------------------------
# CDI (DiscJuggler), after mkdcdisc src/disc_image/formats/cdi.c
# ----------------------------------------------------------------------------
LEAD_IN, LEAD_OUT_FIRST, LEAD_OUT_NEXT = cdiwrite.LEAD_IN, cdiwrite.LEAD_OUT_FIRST, cdiwrite.LEAD_OUT_NEXT
PREGAP, DATA_POSTGAP, CDDA_MIN = cdiwrite.PREGAP, cdiwrite.DATA_POSTGAP, cdiwrite.CDDA_MIN


def build_cdi(folder, img, sessions, volname='disc.cdi'):
    """sessions: list of sessions, each a list of (type, count, ip_product|None).
    type 'data' = Mode 2 Form 1 (2336 bytes stored, mkdcdisc), 'data1' = Mode 1 (2352 raw bytes stored,
    DiscJuggler read mode 2), ('datax', first, n) = Mode 2 stored 2336 whose sectors first .. first + n - 1
    (relative to the track) are Form 2, the others Form 1 (LOG R224). Audio counts are raised to 302 (mkdcdisc's floor).
    The file is written by netgd_send.cdiwrite (LOG R248). Returns the manifest entry."""
    os.makedirs(folder, exist_ok=True)
    path = os.path.join(folder, 'disc.cdi')
    tracks, layout, rows = [], [], []
    number = 0
    for si, sess in enumerate(sessions):
        row, crow = [], []
        for (typ, count, ip) in sess:
            number += 1
            form2 = None
            if isinstance(typ, tuple):
                typ, form2 = typ[0], [typ[1], typ[2]]
            if typ == 'audio':
                count, post = max(count, CDDA_MIN), 0
            else:
                post = DATA_POSTGAP
            form = {'audio': 'audio_2352', 'data': 'cdi_xa_form1_2336', 'data1': 'cdi_mode1_2352',
                    'datax': 'cdi_xa_mixed_2336'}[typ]
            ssz = 2336 if form in ('cdi_xa_form1_2336', 'cdi_xa_mixed_2336') else 2352
            t = {'number': number, 'type': 'audio' if typ == 'audio' else 'data', 'session': si + 1,
                 'form': form, 'sector_count': count, 'pregap': PREGAP, 'postgap': post,
                 'sector_size': ssz, 'file': 'disc.cdi',
                 'img': img, 'ip_product': ip, 'ctrl': 0 if typ == 'audio' else 4,
                 'parsed_sector_count': count + post}
            if form2:
                t['form2'] = form2
            mode = {'audio_2352': cdiwrite.MODE_AUDIO, 'cdi_mode1_2352': cdiwrite.MODE_1}.get(form, cdiwrite.MODE_2)

            def gen(t=t):
                crc = 0
                for n in range(t['sector_count']):
                    s = stored_sector(t, t['start_lba'] + n)
                    crc = zlib.crc32(s, crc)
                    yield s
                t['crc32'] = '%08x' % (crc & 0xFFFFFFFF)
            ct = cdiwrite.CdiTrack(mode, ssz, count, gen, pregap=PREGAP, postgap=post, ctrl=t['ctrl'])
            row.append(t)
            crow.append(ct)
            tracks.append(t)
        layout.append(row)
        rows.append(crow)
    cdiwrite.layout(rows)
    for row, crow in zip(layout, rows):
        for t, ct in zip(row, crow):
            t['start_lba'] = ct.lba          # = the descriptor's start_lba (pregap 150)
            t['file_offset'] = ct.file_offset
            t['bytes'] = t['sector_count'] * t['sector_size']
    with open(path, 'wb') as f:
        info = cdiwrite.write_cdi(f, rows, volname)
    return {'folder': '%02d' % img, 'format': 'cdi', 'file': 'disc.cdi', 'files': ['disc.cdi'],
            'sessions': len(sessions), 'session_lengths': info['session_lengths'], 'data_bytes': info['data_bytes'],
            'descriptor_bytes': info['descriptor_bytes'], 'tracks': tracks}


def cdi_spec_04(small):
    return [[('audio', CDDA_MIN, None)], [('data', 1100 if small else 4000, 'NETGD PROBE 04')]]


def cdi_spec_10(small):
    """Same layout as 04 with a Mode 1 data track (R137 g): does stock take CD_READ byte 1 = 0x24 (Mode 1) here,
    and refuse 0x28 (Mode 2 Form 1)?"""
    return [[('audio', CDDA_MIN, None)], [('data1', 1100 if small else 4000, 'NETGD PROBE 10')]]


def cdi_spec_11(small):
    """Audio only (R148): one session, two audio tracks, no data track. Does stock mount it, and which disc
    format (REQ_STAT byte 1 high nibble, SECNR high nibble) does it report? NetGD assumes 0 (Flycast).
    The size does not depend on --small (audio tracks are already at mkdcdisc's 302-sector floor)."""
    return [[('audio', CDDA_MIN, None), ('audio', CDDA_MIN + 100, None)]]


def cdi_spec_05(small):
    return [[('audio', CDDA_MIN, None), ('audio', CDDA_MIN + 100, None)],
            [('data', 1100 if small else 4000, 'NETGD PROBE 05')]]


# ----------------------------------------------------------------------------
# SD card
# ----------------------------------------------------------------------------
README_01 = """This folder (01) holds the menu (GDmenu or openMenu) of your normal SD card.
Copy the whole 01 folder from your normal card here (or run mksdcard.py with --menu PATH).
"""
README_02 = """This folder (02) must hold the dcload-ip disc as disc.cdi (fixed-IP build).
Build it on the DreamSDK PC with the Dreamcast-Dev-Tools-for-BBA script
scripts\\make_dcload_disc.ps1 and copy the result here as disc.cdi
(or run mksdcard.py with --dcload PATH_TO_CDI).
"""


def crc_file(path):
    c = 0
    with open(path, 'rb') as f:
        while True:
            b = f.read(1 << 20)
            if not b:
                break
            c = zlib.crc32(b, c)
    return '%08x' % (c & 0xFFFFFFFF)


VARIANTS = ((8, 'gdi', gdi_spec_08), (9, 'gdi', gdi_spec_09), (10, 'cdi', cdi_spec_10), (11, 'cdi', cdi_spec_11))


# CD_READ variant set (--set cdvar, LOG R224): the two images tools/cdvar reads (its cases.h holds the lengths
# and CRCs, from cdvar_cases.py). Sizes are fixed (no --small): the contents never change.
# 20 = GDI: track 1 data (2352), track 2 audio, track 3 data (2352, IP.BIN), track 4 data stored 2048.
# 21 = CDI: session 1 audio, session 2 a Mode 2 track stored 2336 with Form 2 sectors 64..95 (+ the postgap).
def gdi_spec_20(small):
    return [('data', 0, 300, None), ('audio', 756, 302, None), ('data', 45000, 200, 'NETGD CDVAR 20'),
            ('data2048', 45350, 100, None)]


def cdi_spec_21(small):
    return [[('audio', CDDA_MIN, None)], [(('datax', 64, 32), 400, 'NETGD CDVAR 21')]]


CDVAR = ((20, 'gdi', gdi_spec_20), (21, 'cdi', cdi_spec_21))


def make_cdvar(outdir, dirs=None, force=False):
    """--set cdvar: images 20 (GDI) and 21 (CDI) into OUTDIR/<dirs[0]> and OUTDIR/<dirs[1]> (default 20, 21;
    the folder names do not change the contents)."""
    dirs = dirs or [n for n, _, _ in CDVAR]
    if len(dirs) != len(CDVAR) or len(set(dirs)) != len(dirs) or any(not 1 <= d <= 9999 for d in dirs):
        raise SystemExit('error: --dirs takes two different folder numbers, e.g. --dirs 170,171')
    if os.path.exists(outdir) and os.listdir(outdir) and not force:
        raise SystemExit('error: %s is not empty (use --force to write into it)' % outdir)
    os.makedirs(outdir, exist_ok=True)
    manifest = {'tool': 'mksdcard', 'version': VERSION, 'small': False, 'set': 'cdvar', 'folders': {}, 'images': {}}
    for (n, kind, spec), d in zip(CDVAR, dirs):
        name = '%02d' % d
        folder = os.path.join(outdir, name)
        e = build_gdi(folder, n, spec(False)) if kind == 'gdi' else build_cdi(folder, n, spec(False))
        e['folder'] = name
        e['img'] = n
        e['file_crc32'] = {fn: crc_file(os.path.join(folder, fn)) for fn in e['files']}
        manifest['images'][name] = e
    with open(os.path.join(outdir, MANIFEST_NAME), 'w') as f:
        json.dump(manifest, f, indent=1, sort_keys=True)
        f.write('\n')
    return manifest


def make_variants(outdir, small=False, force=False, only=None):
    """--set variants: only the extra images 08, 09 (GDI), 10 (CDI, Mode 1) and 11 (CDI, audio only), to copy next
    to an existing card's 01-07. only = a set of folder numbers to build (None = all of them)."""
    plan = [v for v in VARIANTS if only is None or v[0] in only]
    if only is not None and len(plan) != len(only):
        raise SystemExit('error: --only accepts %s' % ','.join(str(v[0]) for v in VARIANTS))
    if os.path.exists(outdir) and os.listdir(outdir) and not force:
        raise SystemExit('error: %s is not empty (use --force to write into it)' % outdir)
    os.makedirs(outdir, exist_ok=True)
    manifest = {'tool': 'mksdcard', 'version': VERSION, 'small': bool(small), 'set': 'variants',
                'folders': {}, 'images': {}}
    for n, kind, spec in plan:
        folder = os.path.join(outdir, '%02d' % n)
        e = build_gdi(folder, n, spec(small)) if kind == 'gdi' else build_cdi(folder, n, spec(small))
        e['file_crc32'] = {fn: crc_file(os.path.join(folder, fn)) for fn in e['files']}
        manifest['images']['%02d' % n] = e
    with open(os.path.join(outdir, MANIFEST_NAME), 'w') as f:
        json.dump(manifest, f, indent=1, sort_keys=True)
        f.write('\n')
    return manifest


def make_card(outdir, menu=None, dcload=None, small=False, force=False):
    if os.path.exists(outdir) and os.listdir(outdir) and not force:
        raise SystemExit('error: %s is not empty (use --force to write into it)' % outdir)
    os.makedirs(outdir, exist_ok=True)
    manifest = {
        'tool': 'mksdcard', 'version': VERSION, 'small': bool(small),
        'sector_crc': {
            'algorithm': 'CRC-32, zlib.crc32 (poly 0xEDB88320, init/xorout 0xFFFFFFFF), 8 lowercase hex digits',
            'fad_to_lba': 'lba = fad - 150',
            'ssz_2048': 'the 2048 user-data bytes of a data sector',
            'ssz_2352': 'the whole raw sector (GDI data: Mode 1 raw; CDI data: sync + header(mode 2) + 2336 stored bytes; audio: PCM)',
            'audio_note': 'audio sectors are 2352 bytes of PCM; the first stereo frame is (lba & 0xFFFF, lba >> 16)',
        },
        'folders': {},
        'images': {},
    }
    d01 = os.path.join(outdir, '01')
    if menu:
        if os.path.exists(d01):
            shutil.rmtree(d01)
        shutil.copytree(menu, d01)
        manifest['folders']['01'] = {'content': 'menu copied from ' + os.path.basename(os.path.abspath(menu))}
    else:
        os.makedirs(d01, exist_ok=True)
        with open(os.path.join(d01, 'README.txt'), 'w') as f:
            f.write(README_01)
        manifest['folders']['01'] = {'content': 'placeholder README.txt (copy the menu folder here)'}
    d02 = os.path.join(outdir, '02')
    os.makedirs(d02, exist_ok=True)
    if dcload:
        shutil.copyfile(dcload, os.path.join(d02, 'disc.cdi'))
        manifest['folders']['02'] = {'content': 'dcload-ip disc.cdi', 'crc32': crc_file(os.path.join(d02, 'disc.cdi'))}
    else:
        with open(os.path.join(d02, 'README.txt'), 'w') as f:
            f.write(README_02)
        manifest['folders']['02'] = {'content': 'placeholder README.txt (put dcload-ip as disc.cdi)'}
    plan = ((3, 'gdi', gdi_spec_03), (4, 'cdi', cdi_spec_04), (5, 'cdi', cdi_spec_05), (6, 'gdi', gdi_spec_06))
    for n, kind, spec in plan:
        folder = os.path.join(outdir, '%02d' % n)
        e = build_gdi(folder, n, spec(small)) if kind == 'gdi' else build_cdi(folder, n, spec(small))
        e['file_crc32'] = {fn: crc_file(os.path.join(folder, fn)) for fn in e['files']}
        manifest['images']['%02d' % n] = e
    os.makedirs(os.path.join(outdir, '07'), exist_ok=True)   # empty on purpose; FAT copy tools may drop it
    manifest['folders']['07'] = {'content': 'empty folder (create it by hand on the card if your copy tool dropped it)'}
    with open(os.path.join(outdir, MANIFEST_NAME), 'w') as f:
        json.dump(manifest, f, indent=1, sort_keys=True)
        f.write('\n')
    return manifest


def main(argv=None):
    ap = argparse.ArgumentParser(description='Build the NetGD/GDEMU probe SD card contents')
    ap.add_argument('outdir')
    ap.add_argument('--menu', help='existing 01 folder (GDmenu/openMenu) to copy as OUTDIR/01')
    ap.add_argument('--dcload', help='dcload-ip CDI to copy as OUTDIR/02/disc.cdi')
    ap.add_argument('--small', action='store_true', help='a few MB instead of ~100 MB (for tests)')
    ap.add_argument('--force', action='store_true', help='write into a non-empty OUTDIR')
    ap.add_argument('--set', choices=('card', 'variants', 'cdvar'), default='card',
                    help='card = the full 01-07 card (default); variants = only the extra images 08, 09 (GDI), '
                         '10 (CDI, Mode 1) and 11 (CDI, audio only); cdvar = the two images tools/cdvar reads '
                         '(20 GDI, 21 CDI with Form 2 sectors)')
    ap.add_argument('--dirs', help='with --set cdvar: the two folder numbers to write (default 20,21)')
    ap.add_argument('--only', help='with --set variants: comma-separated folder numbers to build (e.g. 11)')
    a = ap.parse_args(argv)
    only = None
    if a.only is not None:
        if a.set != 'variants':
            raise SystemExit('error: --only needs --set variants')
        try:
            only = {int(x) for x in a.only.split(',') if x.strip()}
        except ValueError:
            raise SystemExit('error: --only takes folder numbers, e.g. --only 11')
        if not only:
            raise SystemExit('error: --only takes folder numbers, e.g. --only 11')
    dirs = None
    if a.dirs is not None:
        if a.set != 'cdvar':
            raise SystemExit('error: --dirs needs --set cdvar')
        try:
            dirs = [int(x) for x in a.dirs.split(',')]
        except ValueError:
            raise SystemExit('error: --dirs takes two folder numbers, e.g. --dirs 170,171')
    if a.set == 'cdvar':
        m = make_cdvar(a.outdir, dirs, a.force)
    elif a.set == 'variants':
        m = make_variants(a.outdir, a.small, a.force, only)
    else:
        m = make_card(a.outdir, a.menu, a.dcload, a.small, a.force)
    total = 0
    for n, e in sorted(m['images'].items()):
        sz = sum(os.path.getsize(os.path.join(a.outdir, n, fn)) for fn in e['files'])
        total += sz
        print('%s  %-3s %8.1f MB  %d tracks' % (n, e['format'], sz / 1e6, len(e['tracks'])))
    print('total generated: %.1f MB; manifest: %s' % (total / 1e6, os.path.join(a.outdir, MANIFEST_NAME)))
    return 0


if __name__ == '__main__':
    sys.exit(main())
