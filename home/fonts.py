# SPDX-License-Identifier: GPL-2.0-or-later
"""Generate masks in the build directory. No font data is stored in git."""
import os
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "m60/ui"))
import assets


def main(dest):
    folder = os.environ.get("LUMO_FONTS")
    if not folder:
        face = subprocess.check_output(["fc-match", "-f", "%{file}", "DejaVu Sans"], text=True)
        folder = Path(face).parent
    fonts = Path(folder)
    for name in ("DejaVuSans.ttf", "DejaVuSans-Bold.ttf"):
        if not (fonts / name).is_file():
            raise SystemExit("Expected DejaVu Sans regular and bold in LUMO_FONTS")
        print("cargo:rerun-if-changed=" + str(fonts / name))
    # Order matches Font in render.rs.
    assets.FACES = ((25, True), (28, False), (33, True), (43, True), (71, True))
    dest.joinpath("home-glyphs").write_bytes(assets.glyphs(fonts))


if __name__ == "__main__":
    main(Path(sys.argv[1]))
