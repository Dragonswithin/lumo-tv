# SPDX-License-Identifier: GPL-2.0-or-later
"""Share Web's locked Debian source. No host or TV certificate directory."""
from hashlib import sha256
from io import BytesIO
import os
from pathlib import Path
import subprocess
import sys
import tarfile

WEB = Path(__file__).resolve().parent.parent / "web"
NAME = "pool/main/c/ca-certificates/ca-certificates_"
FOLDER = "./usr/share/ca-certificates/mozilla/"
NOTICE = "./usr/share/doc/ca-certificates/copyright"


def checked(path, expected):
    with path.open("rb") as source:
        data = source.read(2 << 20)
    if sha256(data).hexdigest() != expected:
        raise ValueError("Unexpected CA archive, check web/dependencies.lock")
    return data


def main():
    dest = Path(sys.argv[1]).resolve()
    lock, = (s for s in (WEB / "dependencies.lock").read_text().splitlines()
             if s.strip() and not s.startswith("#") and s.split()[-1].startswith(NAME))
    expected, name = lock.split()
    archive = dest / Path(name).name
    os.chdir(os.environ["TMPDIR"])
    if sys.argv[2:] == ["--fetch"]:
        if not archive.exists():
            sys.path.insert(0, str(WEB))
            import fetch
            Path("downloads").mkdir()
            data = checked(fetch.fetch(lock), expected)
            dest.mkdir(exist_ok=True, parents=True)
            with archive.open("xb") as output:
                try:
                    output.write(data)
                    output.flush()
                except BaseException:
                    archive.unlink()
                    raise
        checked(archive, expected)
        print("Verified", archive.name)
        return
    if sys.argv[2:] or not archive.is_file():
        raise ValueError("Use make fetch-player-roots before building Player")
    data = checked(archive, expected)
    contents = subprocess.check_output(["bsdtar", "-xOf", "-", "data.tar.*"], input=data)
    roots = {}
    notice = None
    with tarfile.open(mode="r:*", fileobj=BytesIO(contents)) as source:
        for entry in source:
            if not entry.isfile():
                continue
            if entry.name == NOTICE:
                notice = source.extractfile(entry).read()
            elif entry.name.startswith(FOLDER) and entry.name.endswith(".crt"):
                roots[entry.name] = source.extractfile(entry).read().rstrip() + b"\n"
    if not roots or not notice:
        raise ValueError("Missing trust roots or distribution notice")
    Path("ca-bundle.crt").write_bytes(b"".join(roots[name] for name in sorted(roots)))
    Path("ca-certificates-COPYRIGHT").write_bytes(notice)
    print("Read", len(roots), "locked public roots and their notice.")


if __name__ == "__main__":
    try:
        main()
    except (ValueError, OSError) as error:
        sys.exit(str(error))
