"""netgd.vmsicon: VMS headers (descriptions, palette, icon frames) from synthetic save bytes, robust to garbage;
icons from a whole VMU image (netgd.vmufs)."""

import os
import random
import struct
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

from netgd import vmsicon, vmufs        # noqa: E402

CHECKER = [(x // 8 + y // 8) % 2 for y in range(32) for x in range(32)]
STRIPES = [x % 16 for y in range(32) for x in range(32)]


class Parse(unittest.TestCase):
    def test_data_file(self):
        pal = [0x0000, 0xF00F, 0xFF00, 0x8888] + [0xF000] * 12
        d = vmsicon.build("テスト", "サンプルの説明", app_id="NETGD", frames=[CHECKER, STRIPES], palette=pal,
                          speed=10, data=b"x" * 300)
        i = vmsicon.parse(d)
        self.assertTrue(i.valid)
        self.assertEqual((i.desc, i.dc_desc, i.app_id), ("テスト", "サンプルの説明", "NETGD"))
        self.assertEqual((i.icon_count, i.anim_speed, i.eyecatch, i.data_len), (2, 10, 0, 300))
        self.assertEqual(i.crc_state, "ok")
        self.assertEqual(len(i.frames), 2)
        self.assertEqual(list(i.frames[0]), CHECKER)
        self.assertEqual(list(i.frames[1]), STRIPES)
        self.assertEqual(i.palette[0], (0, 0, 0, 0))            # transparent
        self.assertEqual(i.palette[1], (0, 0, 255, 255))        # ARGB4444 0xF00F = opaque blue
        self.assertEqual(i.palette[2], (255, 0, 0, 255))
        self.assertEqual(i.palette[3], (136, 136, 136, 136))
        rgba = i.rgba(0)
        self.assertEqual(len(rgba), 32 * 32 * 4)
        self.assertEqual(rgba[:4], bytes((0, 0, 0, 0)))         # pixel (0,0): index 0
        self.assertEqual(rgba[8 * 4:9 * 4], bytes((0, 0, 255, 255)))    # pixel (8,0): index 1
        self.assertEqual(i.bgra(0)[8 * 4:9 * 4], bytes((255, 0, 0, 255)))
        self.assertEqual(i.rgba(2), i.rgba(0))                  # frames wrap around
        self.assertEqual(i.frame_interval_ms(), 333)

    def test_nibble_order(self):
        """the high nibble is the left pixel"""
        d = bytearray(vmsicon.build("A"))
        d[0x80] = 0x1F
        i = vmsicon.parse(bytes(d))
        self.assertEqual((i.frames[0][0], i.frames[0][1]), (1, 15))

    def test_game_file_header_at_block_1(self):
        d = vmsicon.build("GAME", "mini game", frames=[CHECKER], game=True)
        self.assertFalse(vmsicon.parse(d).valid)                # block 0 is code, not a header
        i = vmsicon.parse(d, 0x200)
        self.assertTrue(i.valid)
        self.assertEqual(i.desc, "GAME")
        self.assertEqual(i.crc_state, "none")                   # a game's CRC is not this one
        self.assertTrue(vmsicon.parse(d, is_game=True).valid)

    def test_bad_crc_and_cut_off(self):
        d = bytearray(vmsicon.build("CRC", data=b"y" * 100))
        d[0x80 + 512 + 5] ^= 0xFF
        self.assertEqual(vmsicon.parse(bytes(d)).crc_state, "bad")
        short = vmsicon.build("SHORT", frames=[CHECKER, CHECKER, CHECKER])[:0x80 + 512 + 100]
        i = vmsicon.parse(short)
        self.assertTrue(i.valid)
        self.assertEqual(len(i.frames), 1)                      # the frames that are complete
        self.assertIn("cut off", i.problem)
        self.assertEqual(i.crc_state, "none")

    def test_eyecatch_counts_for_crc(self):
        d = vmsicon.build("EYE", eyecatch=3, data=b"z" * 10)
        self.assertEqual(vmsicon.parse(d).crc_state, "ok")

    def test_garbage(self):
        for data in (b"", b"\x00" * 10, b"\x00" * 512, b"\xff" * 2048, None, "text"):
            i = vmsicon.parse(data)
            self.assertFalse(i.valid)
            self.assertIsNone(i.rgba())
            self.assertEqual(i.desc, "")
        h = bytearray(vmsicon.build("X"))
        struct.pack_into("<H", h, 0x40, 0)                       # no icons
        self.assertFalse(vmsicon.parse(bytes(h)).valid)
        struct.pack_into("<H", h, 0x40, 1)
        struct.pack_into("<H", h, 0x44, 9)                       # unknown eyecatch type
        self.assertFalse(vmsicon.parse(bytes(h)).valid)
        self.assertFalse(vmsicon.parse(vmsicon.build("X"), header_offset=-5).valid)
        self.assertFalse(vmsicon.parse(vmsicon.build("X"), header_offset="x").valid)
        rnd = random.Random(7)
        for n in (128, 200, 640, 1536):
            for _ in range(50):
                i = vmsicon.parse(bytes(rnd.getrandbits(8) for _ in range(n)))   # never raises
                if i.valid:
                    self.assertLessEqual(len(i.frames), vmsicon.MAX_ICONS)
                    i.rgba(0)

    def test_text_decoding(self):
        self.assertEqual(vmsicon.decode_text("ABC  ".encode() + b"\x00junk"), "ABC")
        self.assertEqual(vmsicon.decode_text(b"\x81\x40\x82\xa0\x00"), "\u3000あ")
        self.assertEqual(vmsicon.decode_text(b"A\x01B\x7fC"), "ABC")
        self.assertTrue(vmsicon.decode_text(b"\x82"))            # a cut-off double byte: replaced, no error

    def test_speed_zero_is_still(self):
        self.assertEqual(vmsicon.parse(vmsicon.build("S", speed=0)).frame_interval_ms(), 0)


class FromImage(unittest.TestCase):
    def test_all_files_of_a_vmu(self):
        img = bytearray(vmufs.blank())
        vmufs.write_file(img, "SAVE_A", vmsicon.build("SAVE A", "first", frames=[CHECKER]))
        vmufs.write_file(img, "GAME_B", vmsicon.build("GAME B", frames=[STRIPES, CHECKER], game=True),
                         type_=vmufs.TYPE_GAME)
        vmufs.write_file(img, "JUNK_C", bytes([0x5A]) * 512)
        got = vmsicon.from_image(bytes(img))
        self.assertEqual(sorted(got), ["GAME_B", "JUNK_C", "SAVE_A"])
        self.assertEqual((got["SAVE_A"].desc, got["SAVE_A"].crc_state), ("SAVE A", "ok"))
        self.assertEqual((got["GAME_B"].desc, len(got["GAME_B"].frames)), ("GAME B", 2))
        self.assertFalse(got["JUNK_C"].valid)

    def test_broken_images(self):
        self.assertEqual(vmsicon.from_image(b""), {})
        self.assertEqual(vmsicon.from_image(bytes(vmufs.IMAGE_SIZE)), {})     # not formatted
        img = bytearray(vmufs.blank())
        e = vmufs.write_file(img, "LOOP", vmsicon.build("L"))
        vmufs._fat_set(img, e.first, e.first)                   # a FAT chain that never ends
        got = vmsicon.from_image(bytes(img))
        self.assertFalse(got["LOOP"].valid)
        self.assertIn("unreadable", got["LOOP"].problem)


if __name__ == "__main__":
    unittest.main()
