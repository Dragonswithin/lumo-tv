# SPDX-License-Identifier: GPL-2.0-or-later
"""Prepare a private vendor directory for one build. The shared store never changes."""
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import sys

source, work = (Path(p).resolve() for p in sys.argv[1:])
host = "trouble-host-0.8.0"
work.mkdir(mode=0o700)
for folder in source.iterdir():
    if folder.name != host:
        (work / folder.name).symlink_to(folder, target_is_directory=True)
private = work / host
shutil.copytree(source / host, private)
manifest = private / ".cargo-checksum.json"
checksums = json.loads(manifest.read_text())
files = {
    "src/channel_manager.rs": "f86e836da498fb8a54c16b297e6969016b566383ec884da5d5fb861344adeeff",
    "src/connection.rs": "6ab7e3b26a679ee813a65aef7563feb12fe9e08c9b96e1a12d9b5ac6b2f2a836",
    "src/host.rs": "09e8e51b9970f95fa469872c9406e611e622bc75a5ac18615bf49194046fda57",
    "src/security_manager/mod.rs": "c4f25b386269cb747124c485f59c7eeec91f6449a7cf7173611baae24170dd40",
}
if checksums["package"] != "19a566cc37ceaff5cc2a6ff8cc02debd1ee6b95d59ced8830d005da8b080cbe9":
    raise ValueError("Unrecognized TrouBLE release")
for name, digest in files.items():
    if (hashlib.sha256((private / name).read_bytes()).hexdigest() != digest
            or checksums["files"][name] != digest):
        raise ValueError("Unrecognized TrouBLE sources")
for patch in ("controller-privacy.patch", "linux-start.patch", "host-matching.patch",
              "legacy-notice.patch", "remote-pairing.patch", "intervals.patch"):
    subprocess.run(["patch", "--batch", "--quiet", "--fuzz=0", "-p2", "-i",
                    Path(__file__).resolve().with_name(patch)], cwd=private, check=True)
for name in files:
    checksums["files"][name] = hashlib.sha256((private / name).read_bytes()).hexdigest()
manifest.write_text(json.dumps(checksums, separators=(",", ":")))
