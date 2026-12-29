#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Runs all tests of Lumo Remote on this computer. LumoPhoneContractTest.kt is added to them. It
# lets the app set up and control lumo-phone, in a network that has no other devices.
#
# handset.sh PROGRAMS SCRATCH, called by tools/base.sh
#   PROGRAMS has lumo-phone, lumo-hub and neighbors, built for this computer. SCRATCH is a new folder for
#   everything that the run writes. The version LUMO_REMOTE_REV of the app comes from its
#   checkout LUMO_REMOTE. That and Gradle's own folder are only read.
#   For one changed contract set LUMO_PHONE_CASE to its Kotlin method name.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
address=10.0.2.15

if [[ $1 != inside ]]; then
    programs=$(realpath "$1")
    mkdir "$2"
    scratch=$(realpath "$2")
    mkdir "$scratch"/{app,tmp,gradle,work,tv}
    # The kernel closes a folder of the overlay. SCRATCH could not be removed with it.
    trap 'chmod -f u+rwx "$scratch/work/work" || true' EXIT
    git -C "$LUMO_REMOTE" archive "$LUMO_REMOTE_REV" | tar xf - -C "$scratch/app"
    tests="$scratch/app/app/src/test/java/app/lumoremote"
    cp "$here/tests/LumoPhoneContractTest.kt" "$tests/"
    # The released 1.7.0 client predates the installed-apps methods.
    if [[ -f $scratch/app/app/src/main/java/app/lumoremote/InstalledApps.kt ]]; then
        cp "$here/tests/InstalledAppsContractTest.kt" "$tests/"
    elif [[ ${LUMO_PHONE_CASE:-} == installedApps* ]]; then
        echo 'Choose a LUMO_REMOTE_REV with Installed apps.' >&2
        exit 2
    fi
    unshare --user --map-root-user --mount --net --pid --fork --mount-proc --kill-child \
        bash "$here/handset.sh" inside "$programs" "$scratch"
    exit
fi

programs=$2
scratch=$3
gradle=${GRADLE_USER_HOME:-$HOME/.gradle}
layers=lowerdir=$gradle,upperdir=$scratch/gradle,workdir=$scratch/work
mount -t overlay overlay -o "userxattr,$layers" "$gradle"
ip link set lo up
ip address add "$address/24" dev lo

tv=$scratch/tv
unshare --user "$programs/lumo-hub" settings="$tv/library" run="$tv/hub" \
    catalog="$here/../hub/catalog" 2> "$scratch/hub.txt" &
"$programs/neighbors" "$tv" "$address/24" hub > "$scratch/television.txt" &
# A user of its own, because root in here has no other user to become.
unshare --user "$programs/lumo-phone" settings="$tv/settings" run="$tv/phone" base="$tv/base" \
    net="$tv/net" record="$tv/no-record" 2> "$scratch/phone.txt" &
for _ in {1..100}; do
    [[ ! -e $tv/settings/certificate.json ]] || break
    sleep 0.1
done
sleep 0.5

export TMPDIR=$scratch/tmp LUMO_TV_HOST=$address LUMO_TV_PIN=$tv/pin
export LUMO_LAB_WEB_APPS=$tv/extras/web-apps
export ANDROID_HOME=${ANDROID_HOME:-$HOME/Android/Sdk} ANDROID_USER_HOME=$scratch/android
# Java takes the home folder of the user, who is root in here.
export GRADLE_USER_HOME=$gradle JAVA_TOOL_OPTIONS="-Djava.io.tmpdir=$TMPDIR -Duser.home=$HOME"
unset REMOTE_RELEASE_STORE_FILE REMOTE_RELEASE_STORE_PASSWORD
unset REMOTE_RELEASE_KEY_ALIAS REMOTE_RELEASE_KEY_PASSWORD
cd "$scratch/app"
python3 -B "$here/tests/fixture.py" app/src/test/resources/lumo-tv-v1.json "$address" "$tv/pin"
tests=()
if [[ -n ${LUMO_PHONE_CASE:-} ]]; then
    [[ $LUMO_PHONE_CASE =~ ^[a-zA-Z][a-zA-Z0-9_]*$ ]] || exit 2
    suite=LumoPhoneContractTest
    if [[ $LUMO_PHONE_CASE == installedApps* ]]; then
        suite=InstalledAppsContractTest
    fi
    tests=(--tests "app.lumoremote.$suite.$LUMO_PHONE_CASE")
fi
bash ./gradlew --offline --no-daemon --no-build-cache --no-configuration-cache --max-workers=3 \
    -Pkotlin.compiler.execution.strategy=in-process :app:testDebugUnitTest "${tests[@]}" || failed=1
python3 -B - "${failed:-0}" <<'PY'
import sys
import xml.etree.ElementTree as xml
from pathlib import Path

results = Path("app/build/test-results/testDebugUnitTest").glob("TEST-*.xml")
suites = [xml.parse(path).getroot() for path in results]
for suite in suites:
    for case in suite.iter("testcase"):
        for fault in [*case.iter("failure"), *case.iter("error")]:
            text = "\n".join(fault.text.splitlines()[:6])
            print(f"FAILED {suite.get('name')} {case.get('name')}\n{text}")
count = {name: sum(int(suite.get(name)) for suite in suites)
         for name in ("tests", "failures", "errors", "skipped")}
print("Lumo Remote:", count)
for name in ("LumoPhoneContractTest", "LumoTvContractTest", "InstalledAppsContractTest"):
    ours = [s for s in suites if s.get("name") == f"app.lumoremote.{name}"]
    print(f"{name}:", ours and ours[0].get("tests"))
    for line in (ours[0].findtext("system-out") or "").splitlines() if ours else []:
        print("   ", line)
wrong = sum(count.values()) - count["tests"]
sys.exit(bool(wrong or not count["tests"] or sys.argv[1] != "0"))
PY
