"""Build and verify the Finder layout without Apple Events or a GUI session."""
from pathlib import Path
import sys

import dmgbuild
from ds_store import DSStore


def main():
    mode, name, directory = sys.argv[1:4]
    folder = Path(directory)
    bundle = name + ".app"
    positions = {bundle: (163, 217), "Applications": (477, 217)}
    if mode == "check":
        with DSStore.open(str(folder / ".DS_Store"), "r") as store:
            window = store["."]["bwsp"]
            assert "{640, 380}" in window["WindowBounds"]
            assert not window["ShowToolbar"] and not window["ShowSidebar"]
            view = store["."]["icvp"]
            assert view["backgroundType"] == 2 and view["backgroundImageAlias"]
            assert view["iconSize"] == 112 and view["arrangeBy"] == "none"
            for item, xy in positions.items():
                assert tuple(store[item]["Iloc"]) == xy, item
        assert (folder / ".background.tiff").stat().st_size > 0
    elif mode == "build":
        dmgbuild.build_dmg(str(folder / "installer.dmg"), name, settings={
            "format": "UDZO",
            "compression_level": 9,
            "files": [sys.argv[4]],
            "symlinks": {"Applications": "/Applications"},
            "background": str(folder / "install.png"),
            "window_rect": ((180, 140), (640, 380)),
            "icon_size": 112,
            "text_size": 13,
            "icon_locations": positions,
            "show_toolbar": False,
            "show_sidebar": False,
            "show_status_bar": False,
            "show_pathbar": False,
        })
    else:
        raise SystemExit("Expected build or check")


if __name__ == "__main__":
    main()
