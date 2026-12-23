"""Builds crates/hub-drivers/data/rongyuan-boards.tsv from the data of sharkfin (GPL-3.0).

Usage: python scripts/rongyuan-boards.py <checkout of sharkfin>
See docs/protocols/rongyuan.md for the columns.
"""

import json
import pathlib
import sys

# Companies whose name says something to the owner. The others are names of drivers.
BRANDS = {
    "AttackShark": "Attack Shark", "akko": "Akko", "Akko": "Akko", "MonsGeek": "MonsGeek",
    "EPOMAKER": "Epomaker", "YUNZII": "YUNZII", "Hator": "Hator", "AJAZZMOUSE": "Ajazz",
    "gamakay2": "Gamakay", "Keydous": "Keydous", "KiiBoom": "KiiBoom", "ikbc": "iKBC",
    "VGNNEON": "VGN", "VGN": "VGN", "MageGee": "MageGee", "WOMIER": "Womier", "MSI": "MSI",
    "Skyloong": "Skyloong", "cherry": "Cherry", "NOPPOO": "Noppoo", "ABKO": "ABKO",
    "ROYALAXE": "Royalaxe", "EWEADNV": "Eweadn", "MEETION": "Meetion", "KBDIY": "KBDiy",
    "EvoFox": "EvoFox", "JEDEL": "Jedel", "MICROPACK": "Micropack", "Darmoshark": "Darmoshark",
    "KREO": "Kreo", "TECKNET": "TeckNet", "COLORFUL": "Colorful", "DELUX": "Delux",
    "QwertyKeys": "Qwertykeys", "COOLKILLER": "CoolKiller",
}

root = pathlib.Path(sys.argv[1]) / "app/src-tauri/data"
load = lambda name: json.loads((root / name).read_text(encoding="utf-8"))
layouts, firmware, vendor = map(
    load, ("light-layouts.json", "led-flags.json", "led-flags.vendor.json"))


def name(board):
    text = " ".join(board["displayName"].split())
    brand = BRANDS.get(board["company"], "")
    squash = lambda s: "".join(s.lower().split())
    return text if not brand or squash(text).startswith(squash(brand)) else f"{brand} {text}"


def lights(board):
    """Family, option for all colors, wave directions and brightness steps, or - if unsure."""
    layout = layouts.get(board["lightLayout"])
    if board.get("ledFlagsSwapped"):
        rainbow = 7  # seen on hardware
    else:
        flags = firmware.get(str(board["id"])) or vendor.get(str(board["id"])) or {}
        rainbow = flags.get("rainbow")
        if flags.get("fixed", 15 - (rainbow or 0)) != 15 - (rainbow or 0) or not layout:
            return "-"
    if board["family"] not in ("gen2", "yc500") or rainbow not in (7, 8):
        return "-"
    directions, steps = 4, 4  # the common layout
    if layout:
        effects = {effect["mode"]: effect for effect in layout["effects"]}
        if not layout["rgb"] or not {1, 2, 4, 6} <= effects.keys():
            return "-"
        options = effects[4].get("options") or []
        directions = sum(option is not None for option in options)
        steps = layout["brightnessMax"]
        assert options in ([], ["Right", "Left", "Down", "Up"], [None, None, "Down", "Up"])
    return f"{board['family'][0]}{rainbow}{directions}{steps}"


rows = []
for board in sorted(load("devices.json"), key=lambda board: board["id"]):
    ids = f"{board['vendorId']:04x}:{board['productId']:04x}"
    rows.append(f"{board['id']}\t{ids}\t{lights(board)}\t{name(board)}\n")
out = pathlib.Path(__file__).parent.parent / "crates/hub-drivers/data/rongyuan-boards.tsv"
out.write_text("".join(rows), encoding="utf-8", newline="\n")
print(len(rows), "boards,", sum("\t-\t" not in row for row in rows), "with lights")
