#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Called in home/ by tools/home.sh. The Android checkout is read-only.
set -euo pipefail
test "${TMPDIR:-}" != "" && test -n "${CARGO_TARGET_DIR:-}"
here=$PWD
repo=${LUMO_REMOTE:-"$here/../../lumo-remote"}
pin=${LUMO_REMOTE_REV:-8ad1c4162bc0b5bd901eb7e8a16be844108d8b10}
case "$pin" in
    c4b1052edb1c4b2be4dc0ede5e10b3191763afd2|8ad1c4162bc0b5bd901eb7e8a16be844108d8b10) ;;
    *) echo 'Expected the reviewed Lumo Remote 1.1.2 or 1.2.0 tree' >&2; exit 2 ;;
esac
mkdir "$TMPDIR/handset"
git -C "$repo" archive "$pin" | tar xf - -C "$TMPDIR/handset"
cd "$TMPDIR/handset"
export LUMO_CONTRACT="$CARGO_TARGET_DIR/release/examples/contract"
export LUMO_TV_MENU="$PWD/docs/reference/tv.tsv"
export ANDROID_USER_HOME="$TMPDIR/phone-user"
export ANDROID_HOME="${ANDROID_HOME:-$HOME/Android/Sdk}"
unset REMOTE_RELEASE_STORE_FILE REMOTE_RELEASE_STORE_PASSWORD REMOTE_RELEASE_KEY_ALIAS REMOTE_RELEASE_KEY_PASSWORD
export JAVA_TOOL_OPTIONS="-Djava.io.tmpdir=$TMPDIR"
echo '475d08b9c31cebb166e6eadb0709db5eda285dbd56c4a5db5bb14c3101c7e9f7  docs/reference/tv.tsv' | sha256sum -c -
cp "$here/tests/LumoHomeContractTest.kt" app/src/test/java/app/lumoremote/
bash ./gradlew --offline --no-daemon --no-build-cache --no-configuration-cache \
    --max-workers=3 -Pkotlin.compiler.execution.strategy=in-process :app:testDebugUnitTest
python3 -Bs - "$pin" <<'PY'
import sys
from pathlib import Path
import xml.etree.ElementTree as xml

suites = [xml.parse(path).getroot() for path in
          Path("app/build/test-results/testDebugUnitTest").glob("TEST-*.xml")]
ours = [s for s in suites if s.get("name") == "app.lumoremote.LumoHomeContractTest"]
if len(ours) != 1 or int(ours[0].get("tests")) != 5:
    raise SystemExit("Missing Lumo Home compatibility checks")
if any(int(s.get(key)) for s in suites for key in ("skipped", "failures", "errors")):
    raise SystemExit("Incomplete handset run")
print("Lumo Remote", sys.argv[1][:7], sum(int(s.get("tests")) for s in suites),
      "JVM tests passed, including 5 Rust integration tests")
PY
