#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Prepare only a disposable, offline Litefin launcher for the HTTP range control."""
from hashlib import sha256
import os
from pathlib import Path
import stat

HERE = Path(__file__).resolve().parent
SOURCE = HERE.parents[1] / "runtime/launch.c"
REVIEWED = "4768fc0469e4069627f8694a393cdf56172853d2372a9dd5687626281bd9f99b"


def launcher(source):
    if sha256(source).hexdigest() != REVIEWED:
        raise SystemExit("Unexpected Web launcher source")
    text = source.decode()
    changes = (
        ('"WPE_SHELL_DISABLE_MEDIA_DISK_CACHE=1",',
         '"WPE_SHELL_DISABLE_MEDIA_DISK_CACHE=1",\n'
         '#ifdef LUMO_LAB_STREAM\n'
         '                   "WEBKIT_GST_USE_PLAYBIN3=1",\n'
         '#endif'),
        ('static pid_t pids[ROLES];', '#include "launcher.h"\nstatic pid_t pids[ROLES + 1];'),
        # Keep the selected-app and credential guards. No resolver snapshot
        # was opened. Only use the online sandbox in the new, empty net.
        ("        if (networking) {", "        lab_network();\n        if (networking) {"),
        ('ROOT "/ca-bundle.crt"', '"/lab-root.crt"'),
        ('        CHECK(chroot("."));', '        pids[ROLES] = lab_start();\n        CHECK(chroot("."));'),
        ("for (int role = 0; role < ROLES; role++)",
         "for (int role = 0; role <= ROLES; role++)"),
        ("for (int k = 0; k < ROLES; k++)", "for (int k = 0; k <= ROLES; k++)"),
    )
    for old, new in changes:
        if text.count(old) != 1:
            raise SystemExit("Unexpected launcher layout")
        text = text.replace(old, new)
    return text


if __name__ == "__main__":
    scratch = Path(os.environ["TMPDIR"]).resolve(strict=True)
    work = Path.cwd()
    if (scratch.parent != Path("/var/tmp") or not scratch.name.startswith("project-step.")
            or work.parent != scratch or not work.name.startswith("movie.")
            or any(d.stat().st_uid != os.getuid() or stat.S_IMODE(d.stat().st_mode) != 0o700
                   for d in (scratch, work))):
        raise SystemExit("Use a disposable Web trial in private scratch")
    result = launcher(SOURCE.read_bytes())
    with Path("fixture-launch.c").open("x") as stream:
        stream.write(result)
