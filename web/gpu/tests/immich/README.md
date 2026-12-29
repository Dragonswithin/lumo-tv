# Immich Lite motion test

Use an empty Web app store in a disposable offline guest. This test keeps
the publisher's `immich-lite` ID so the viewer recognizes the timeline,
photo viewer and Back. Never install the fixture over an existing profile
or include it in a release.

## Prepare the packages

Use Python 3.11 or newer, bsdtar and the local Immich Lite 0.3.2 IPK
from the [pinned trial](../../../trials.py). Run these commands from the
checkout inside the same private `project_step.py` session as the test.
The builder never downloads or installs anything.

```sh
python3 -IB web/gpu/tests/immich/build.py \
    "$TMPDIR/com.cgbeaulieu.immichlite.ipk" "$TMPDIR/immich.lwa"
python3 -IB web/gpu/tests/immich/build.py --tv \
    "$TMPDIR/com.cgbeaulieu.immichlite.ipk" "$TMPDIR/immich-tv.lwa"
```

Both variants verify the IPK and original package before adding a local
data source to the entry page. The 63 files include 40 numbered SVG
landscapes. The original JavaScript still parses the timeline, arranges
the photos and responds to every key. `--tv` uses the reviewed
`tv_layout` styles and cover cache. Use separate copies of the clean
guest for the two packages.

| Mode | Bytes | SHA-256 |
| --- | ---: | --- |
| Default | 185,313 | `61884ed1457e7341385523e6e0e1a0363b65ea7897c950c98c7f132a5cab04e1` |
| `--tv` | 192,212 | `7bdf5c3cff9de941aeeea215b25e762af3207e4a46512afe59e125f5f12de8dc` |

[The fixture](offline.js) supplies a synthetic guest and one date bucket.
The literal `offline` chooses the app's existing saved-profile path. No
account, credential or server is involved. The package has no network or
saved-login permission. Its data source rejects writes and unknown reads.

## Remote checks

Start **Immich Motion Lab** in the ordinary motion-capable viewer.
At 1920 × 1080 the host check showed five photos per row. Let each
selection settle and use only the remote.

| Press | Expected selection | What to check |
| --- | --- | --- |
| Right | 01 → 02 | Focus moves while the grid stays still. |
| Down four times | 07 → 12 → 17 → 22 | The last two moves scroll down. |
| OK, Right | 22 of 40 → 23 of 40 | Each visible photo load can trigger a fade. |
| Back | 23 | The grid keeps its scroll position. |
| OK, Left, Back | 23 → 22 → grid on 22 | Restoring focus also works in reverse. |
| Up four times | 17 → 12 → 07 → 02 | The grid scrolls back to the top. |

Use the same package and sequence for CPU and GPU checks. Compare motion
and cancellation counters alongside the displayed numbers. An observer
hint or a successful photo load alone cannot establish a GPU flip.
