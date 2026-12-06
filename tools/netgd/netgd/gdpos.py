"""GDmenu positions: which `52 82 n` boots which SD folder on NetGD b4 (no Qt, no network).

NetGD b4's `52 82 n` is POSITIONAL (common/psload/src/run6h.rs gd_target): n is the n-th top-level numbered folder that
holds a disc image, 1-based, in ascending folder-number order -- not the folder number (older firmware and stock GDEMU
take the number).  A folder without an image is skipped, so every folder after it is booted by a smaller n than its
number.  This module redoes the firmware's count (mcu/netgd/src/b4_card.rs folder_no / folder_has_image,
discimg::slot::number_of) from an SD listing, as tools/netgd-menu/src/nm_fwpos.c does on the Dreamcast:

  numbered folder   a root DIRECTORY whose name is 2..4 ASCII digits, value 1..9999 ("01", "151", "0151");
                    two names for one number ("08" and "008"): the FIRST in directory order counts, the other is
                    never booted (status "dup");
  with an image     a non-directory entry in it whose 8.3 extension is GDI, CDI or CUE (case-insensitive; CUE: the
                    product build NETGD_B4_CUE=1).  Not ISO, and the file is not parsed.

What the PC cannot see (netgd-mgr lists FatFs long names, without attributes or clusters), unlike nm_fwpos.c's raw
walk: a raw 8.3 name with a space inside ("01 5" read by the firmware as folder 01), entries with attribute bits the
firmware skips (0x08 with others) and folders whose first cluster is 0.  No PC tool writes those; a card that has
them shows positions the firmware may not agree with (the netgd-menu on the Dreamcast stays the reference).
"""

IMAGE_EXTS = ("GDI", "CDI", "CUE")
MAX_NUMBER = 9999

OK = "ok"               # booted by `52 82 position`
NOIMAGE = "noimage"     # numbered, but no GDI/CDI/CUE inside: skipped by the count
DUP = "dup"             # another folder with the same number comes first in directory order: never booted


def folder_number(name):
    """discimg::slot::number_of: the number a folder name stands for (2..4 digits, >= 1), else None"""
    if not isinstance(name, str) or not 2 <= len(name) <= 4:
        return None
    if not all("0" <= c <= "9" for c in name):
        return None
    v = int(name)
    return v if v >= 1 else None


def sfn_ext(name):
    """the 3-letter extension of the 8.3 short name FAT gives this long name (upper case, '' when none):
    leading dots and spaces are dropped, the part after the last dot is cut to 3 characters ("x.gdix" -> GDI)"""
    n = (name or "").lstrip(". ")
    if "." not in n:
        return ""
    return n.rsplit(".", 1)[1].replace(" ", "")[:3].upper()


def is_image_name(name):
    return sfn_ext(name) in IMAGE_EXTS


def has_image(children):
    """children: iterable of (name, is_dir)"""
    return any(not is_dir and is_image_name(n) for n, is_dir in children)


class FolderPos(object):
    """one numbered top-level folder: its number, its GDmenu position (None when not booted) and why"""
    __slots__ = ("name", "number", "position", "status", "image")

    def __init__(self, name, number, position=None, status=OK, image=False):
        self.name, self.number, self.position, self.status, self.image = name, number, position, status, image

    @property
    def shifted(self):
        """booted by another number than its folder number (a folder below it has no image, or 01 is missing)"""
        return self.position is not None and self.position != self.number

    def __repr__(self):
        return "FolderPos(%r, %r, %r, %r)" % (self.name, self.number, self.position, self.status)

    def __eq__(self, o):
        return isinstance(o, FolderPos) and (self.name, self.number, self.position, self.status) == \
            (o.name, o.number, o.position, o.status)


def positions(root):
    """root: the card root in DIRECTORY ORDER, as [(name, is_dir, children)] with children [(name, is_dir)].
    -> {name: FolderPos} for every numbered folder (other entries are not in the result)."""
    first = {}              # number -> index of the folder the firmware takes for it
    found = []
    for name, is_dir, children in root:
        if not is_dir:
            continue
        num = folder_number(name)
        if num is None:
            continue
        img = has_image(children or ())
        fp = FolderPos(name, num, None, OK if img else NOIMAGE, img)
        if num in first:
            fp.status = DUP
        else:
            first[num] = len(found)
        found.append(fp)
    pos = 0
    for num in sorted(first):
        fp = found[first[num]]
        if fp.image:
            pos += 1
            fp.position = pos
    return {fp.name: fp for fp in found}


def position_list(root):
    """the firmware's list: [folder number] where index + 1 is the `52 82` position"""
    return [fp.number for fp in sorted(positions(root).values(), key=lambda f: f.number) if fp.position is not None]


def from_entries(entries):
    """GUI SdEntry list (directory order) -> positions()"""
    return positions([(e.name, e.is_dir, [(c.name, c.is_dir) for c in (e.children or ())]) for e in entries])
