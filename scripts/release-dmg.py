"""Build and inspect the release disk image without a Finder session."""

import json
import subprocess
import sys
import tempfile
from pathlib import Path

from dmgbuild import build_dmg
from ds_store import DSStore


def build(bundle):
    root = Path(__file__).resolve().parents[1] / "src-tauri"
    config = json.loads((root / "tauri.macos.conf.json").read_text())["bundle"]["macOS"]["dmg"]
    background = root / config["background"]
    size = config["windowSize"]
    locations = {}
    for name, key in (("Timelet.app", "appPosition"), ("Applications", "applicationFolderPosition")):
        point = config[key]
        locations[name] = (point["x"], point["y"])

    image = bundle / "dmg" / "Timelet.dmg"
    image.parent.mkdir(exist_ok=True)
    build_dmg(str(image), "Timelet", settings={
        "files": [str(bundle / "macos" / "Timelet.app")],
        "symlinks": {"Applications": "/Applications"},
        "icon": str(root / "icons/icon.icns"),
        "background": str(background),
        "window_rect": ((160, 120), (size["width"], size["height"])),
        "icon_locations": locations,
        "icon_size": 96,
    })

    with tempfile.TemporaryDirectory() as mount:
        subprocess.run(["hdiutil", "attach", "-readonly", "-nobrowse", "-mountpoint", mount, image], check=True)
        try:
            volume = Path(mount)
            subprocess.run(
                ["codesign", "--verify", "--deep", "--strict", volume / "Timelet.app"],
                check=True,
            )
            if (volume / ".background.png").read_bytes() != background.read_bytes():
                raise ValueError("DMG artwork mismatch")
            if not (volume / "Timelet.app").is_dir() or (volume / "Applications").readlink() != Path("/Applications"):
                raise ValueError("Missing app or Applications link")
            with DSStore.open(str(volume / ".DS_Store"), "r") as store:
                view = store["."]["icvp"]
                if view["backgroundType"] != 2 or not view["backgroundImageAlias"]:
                    raise ValueError("Missing Finder background")
                for name, point in locations.items():
                    if store[name]["Iloc"] != point:
                        raise ValueError(f"Incorrect Finder position for {name}")
        finally:
            subprocess.run(["hdiutil", "detach", mount], check=True)


if __name__ == "__main__":
    build(Path(sys.argv[1]).resolve())
