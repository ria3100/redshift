# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""Makes the font with the symbols that the terminal shows; run by scripts/symbols.sh.

Takes the font of Nerd Fonts and the file to write. The same input gives the same bytes.
"""

import sys
from pathlib import Path

from fontTools.subset import Options, Subsetter
from fontTools.ttLib import TTFont

FAMILY = "Redshift Symbols"
VERSION = "1.0"
HERE = Path(__file__).parent

# https://learn.microsoft.com/typography/opentype/spec/name#name-ids
NAMES = {
    1: FAMILY,
    2: "Regular",
    3: f"{FAMILY} {VERSION}",
    4: FAMILY,
    5: f"Version {VERSION}",
    6: FAMILY.replace(" ", ""),
    10: "Symbols for the terminal of Redshift. Changed from the symbols-only font of Nerd Fonts 3.5.1 "
    "(https://github.com/ryanoasis/nerd-fonts): symbols were left out, and the font was renamed.",
    13: "The symbols are from several projects, each under its own license; see Symbols.txt, which comes "
    "with Redshift.",
}
COPYRIGHT = 0


def entries(name):
    """The lines of a list, without comments, as words."""
    for line in (HERE / name).read_text(encoding="utf-8").splitlines():
        if line and not line.startswith("#"):
            yield line.split()


def listed(name):
    """The code points of a list of ranges."""
    points = set()
    for words in entries(name):
        first, _, last = words[0].partition("-")
        points |= set(range(int(first, 16), int(last or first, 16) + 1))
    return points


def rename(font):
    table = font["name"]
    notices = {record.toUnicode() for record in table.names if record.nameID == COPYRIGHT}
    if len(notices) != 1:
        sys.exit(f"error: expected one copyright notice, found {sorted(notices)}")
    table.names = []
    notice = f"{notices.pop()}. Other copyrights, and the licenses, are in Symbols.txt, which comes with Redshift."
    for number, text in sorted({COPYRIGHT: notice, **NAMES}.items()):
        table.setName(text, number, 3, 1, 0x409)


def main():
    source, output = sys.argv[1:]
    font = TTFont(source, recalcTimestamp=False, recalcBBoxes=False)
    glyphs = font.getBestCmap()

    left_out = listed("left-out.txt")
    stand_ins = {int(words[0], 16): int(words[1], 16) for words in entries("stand-ins.txt")}
    if unknown := (left_out | set(stand_ins) | set(stand_ins.values())) - set(glyphs):
        sys.exit(f"error: not in the font: {[f'{point:04X}' for point in sorted(unknown)]}")
    if wrong := (set(stand_ins) - left_out) | (set(stand_ins.values()) & left_out):
        sys.exit(f"error: cannot be a stand-in, or have one: {[f'{point:04X}' for point in sorted(wrong)]}")

    for table in font["cmap"].tables:
        if table.isUnicode() and table.format == 12:
            table.cmap.update({point: glyphs[other] for point, other in stand_ins.items()})
    wanted = (set(glyphs) - left_out) | set(stand_ins)

    options = Options(layout_features=[], name_IDs=["*"], name_languages=["*"], notdef_outline=True)
    options.drop_tables += ["FFTM", "PfEd", "GSUB", "GPOS", "GDEF"]
    subsetter = Subsetter(options)
    subsetter.populate(unicodes=wanted)
    subsetter.subset(font)
    rename(font)
    font.save(output, reorderTables=True)

    if set(TTFont(output).getBestCmap()) != wanted:
        sys.exit("error: the font has other symbols than it should")
    print(f"{len(wanted)} symbols")


main()
