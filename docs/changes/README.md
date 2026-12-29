# One change at a time

**M60-D1 · firmware 11.0.120.1-1 · group 215 · December 28, 2026**

The reference TV runs [Lumo as its only system](../alone.md).
Use the recorded result for the [installed build](../handoff.md) as
the control. Start only the new candidate in a disposable guest and
check what changed. Keep the fixed fallback for failures. Ship ready
changes together in one TV restart under the
[project rule](../../AGENTS.md#one-guest-start-and-one-fixed-fallback).
The [release issues](../issues.md) distinguish measurements
on this TV from guest results and work that still needs an observer.

For work on the current base, see [movie completion](movie-completion.md),
[Chromecast sound and video](cast.md), [upright playback](cast-portrait.md),
[streaming trials](cast-streaming.md), [sound timing](film-sound.md),
[picture list and page entry](menu-rows.md),
[Lumo Hub on the bare system](hub.md),
[installing Lumo Player](player-install.md), [Web Engine, Litefin and Immich Lite](web.md),
[GPU presentation in the ARM guest](web-graphics.md) and
[direct and segmented Web playback](web-streaming.md). The comparisons below
record the earlier environment.

## SmartCast comparisons through December 21, 2026

**[Lumo Home](home.md) was in emulator development.** That comparison
replaced a whole program in a disposable guest. Existing physical
installations and comparisons remain separate.

**Read-only status was available on the PC.** The
[temporary ARM observer](manager.md#physical-observer-trial) ran on
the M60-D1 and was removed. The physical baseline then included changes 1 and 2.

[Reproduce the results](../reproduce.md) from the included data or
build each changed file locally from your own unmodified copy.

**Changes 1 and 2 were active on the TV.** The [camera check](settings.md#camera-check-after-restart)
confirmed the shorter Settings transition on three openings.
The [storage check](storage.md#physical-process-comparison) found
one daemon and no recurring sleep process after a separate restart.
The system mount was read-only. Both changes stayed in those controls.
That stage awaited the owner's decision. The comparisons
between Settings files used the emulator. The two existing
[service fixes](../apps.md#existing-service-changes) in the `current`
comparison stayed in place.

The [remaining comparisons](next.md) keep both installed changes in the
reference. Use `make review-candidates` for the offscreen results.
The [physical follow-up](observations.md) found 0.127% background
CPU on active HDMI-5. Both dismissals returned to video, both left
two UI ticks and the service identities held steady. In a
[timed physical opening](observations.md#opening-delay) the first
camera frame past halfway was 573–630 ms after starting Menu on
the PC.

The [later controller work](../remote.md#faster-pc-commands) changed
the PC client and web remote. Both installed TV files stayed in place.
In one [camera pair](observations.md#fresh-and-connected-menu),
Settings reached the same threshold at 120–168 ms connected and
404–457 ms fresh. Both Exit presses restored HDMI-5.

| Change | Only component varied | What to check | Decision on December 21 |
| --- | --- | --- | --- |
| [Lumo Home](home.md) | Control API manager in a disposable guest | Handset input, visible frames, service health and restoration | Emulator only. The full remote contract is still required. |
| [Lumo observer](manager.md#physical-observer-trial) | Temporary process in TV RAM | Selection, idle activity, unchanged service identities and removal | Passed and removed. The PC viewer remains available. |
| [Settings transition](settings.md) | Native Settings background resource | Time to the intended row and return to the input | Verified on one TV. The five-position slide was gone and both Exit and Back restored HDMI-5. |
| [Storage launcher](storage.md) | Waiting for the existing child | Child creation, retries, duplicate processes and continued operation | Was active on one TV. Polling stopped in the sampled interval. The cause of an early emulator exit remains open. |
| [SmartCast startup](startup.md) | How the last service is launched | Ownership, restart and shutdown | Hold. One fewer exited process comes with a different supervisor. |
| [Background timer](timer.md) | Delay calculation in the shared timer worker | CPU, switches, callbacks and first use | Emulator only. The original zero-wait variant increased switches. |
| [Background period](next.md#what-the-guest-changes) | One callback period in the native app | CPU, signal changes, controls and wake | Hold for an active-input explanation. |

In the December 20 follow-up, **nine of ten guest boots passed**.
We ran two row checks, two rapid key checks, one overlay observation
and five controls attempts. One controls attempt stopped at an
[early storage exit](storage.md#exclusions-and-cost). Other studies
and the eight filesystem checks are counted separately.

The [first 13-input comparison](controls.md) covers Settings, storage and
SmartCast startup in separate guests. Each passed the menu, volume
and service checks on a completed boot. A [separate comparison](storage.md#with-one-step-settings-installed)
repeated the same inputs with change 1 in both guests. Its boots are
outside the ten counted above. The timer remains on hold.
The [storage client tests](storage.md#storage-sessions-and-standby)
also passed with change 1 in both guests. A [second diagnostic exit](storage.md#a-second-early-exit)
remains unexplained. The owner reviewed the limitation and chose to
proceed with the launcher alone.
See [HDMI routing](../hdmi.md) and [remote controls](../remote.md).
There is no change to the display model, remote mapping,
Cast receiver, privacy settings or update policy in any candidate.

## Which baseline is covered

In a saved file comparison, each candidate's starting file was
identical in the December 14 system backup and the matching group 215
package. None appears among the 17 modified system files in the
December 19 inventory. The owner's other Settings edits, working
storage daemon and SmartCast manager are separate files. Do not
restore a complete directory to revert a single change. The saved
inventory predates the Settings deployment. For that change, a fresh
read from the running TV confirmed the original file, its metadata and
the related resources. The separate [matched menu check](settings.md#matching-the-current-menu)
included the earlier edits in both fresh setup runs. For change 2,
the live launcher matched the package. A separate readback verified
the [installed version](storage.md#physical-installation) and all
13 companion checksums after restart.

## Comparison builds

- Emulator `9a29d9e` with stock harness `2324146` supplied the initial
  port timings, empty-input tests, timer and background observations,
  rapid keys on empty HDMI-1 and both supervision studies.
- Emulator `f9f66b0` with stock harness `bc5d7e7` supplied the reverse
  HDMI-5 run order, [connecting after selection](../hdmi.md#selecting-hdmi-5-before-attaching-the-source),
  [revisiting HDMI-5](../hdmi.md#revisiting-hdmi-5),
  the [Back-first control](../remote.md#reversing-the-key-order-in-the-emulator)
  and the navigation, service and overlay checks. The eight independent
  undo trials and the storage launcher follow-up after change 1 used
  this second stock harness.

The private stock checkout holds the pinned test attachments and exact
reproduction steps in `docs/sx7a-responsiveness.md` and
`docs/sx7a-one-change.md`. The storage follow-up, including the
headless client fixture and the exit recorder, is documented separately
in `docs/sx7a-storage-check.md`. The new offscreen runs with the
waiting launcher and short panel fixed are in `docs/sx7a-remaining.md`
there. Public examples contain measurements only.

## How the trials are separated

1. Start a disposable copy of the verified public installation with the
   offline HDMI-1 checkpoint. Keep the same local-only service setup on
   both sides of a comparison. There is no network, real USB media or TV
   connection. Each trial starts fresh.
2. Use identical service builds, source, connection order, guest clock
   and emulator version for a control and its candidate. A comparison
   using the original services is identified separately. Change one
   file. Keep the kernel, boot settings, drivers and unrelated
   resources fixed. The shared timer experiment is on hold.
3. Check the requested screen or process directly. A transmitted key,
   active HDMI receiver or resident service alone is insufficient.
   Exclude incomplete runs, early service exits and failed startup or
   display checks from results. Keep the reason in the record. The
   [HDMI-5 exclusion](../hdmi.md#selecting-hdmi-5-before-attaching-the-source)
   distinguishes a graphics timeout from an ordinary startup warning.
4. Undo the candidate and verify the pre-trial state. Then discard the
   disposable card. A comparison to a different reference is a separate
   result, even if the same candidate is involved.

## Independent rollback evidence

The [eight filesystem trials](../../examples/rollback.csv) used the
current storage and SmartCast builds. They exercised guest storage
without starting the guest processes. Each condition used a new card.
The harness checked the source file identity, predicted the entire
system partition with one replacement, verified it after writing, and
compared the entire partition again after undo.

| Candidate | File bytes | Byte positions changed | Normal undo | Interrupted undo |
| --- | ---: | ---: | --- | --- |
| Settings | 608 | 4 | Pass | Pass |
| Storage launcher | 515 | 55 | Pass | Pass |
| SmartCast startup | 1,097 | 86 | Pass | Pass |
| Shared timer | 168,816 | 4 | Pass | Pass |

The interrupted trial raised an exception after verifying the
candidate, while the host could still run cleanup. In all eight cases
the **512 MiB system partition** returned to its starting digest and
the two saved services remained intact. The harness then restored the
public installation and verified every sector. Separate synthetic
tests exercised short writes, unintended byte changes and wrong
inputs. These checks do not simulate power loss or prove recovery
of a TV that cannot start.

## Before any later physical rollout

Use the owner's [standing testing permission and hold rule](../board.md#when-a-change-is-allowed)
for the reference set at this stage. Start from the **actual working
state at that time**.
Keep the original file, metadata, ownership, permissions, links, matching
build and any earlier edits together in the private record. Check the
proposed difference against that state and rehearse restoring only that
difference in an isolated copy. Keep a working route back to the previous
state. If the change could prevent startup or remove access, leave it off
the TV. [Independent recovery remains unverified](../board.md).

Use the fields below in the private trial record. Only a change that
actually reaches the set belongs in the physical TV inventory. Keep
emulator measurements and live observations in separate entries.

| In that entry | What to retain |
| --- | --- |
| Starting point | Date, build, prior accepted changes, input and connection order, expected service behavior and a reference measurement |
| One intended difference | Candidate name, exact file, original and proposed digests, metadata, intended effect, and unaffected dependencies |
| Evidence and gaps | Matching emulator control, observed benefit, first-use cost, failures, untested functions and the reason for proceeding or holding |
| Reversal | Pre-change copy, independent undo result, access required for undo and how to confirm the prior state |
| Outcome | Untried, kept, stopped or reversed, with observations, regressions and the next known working baseline |

Compare the result with that entry before considering another change.
After an accepted change, establish a fresh baseline. After a regression,
undo only that change and verify the previous state before continuing.
Do not bundle candidates, replace unrelated files from an old backup
or treat independent passes as proof the changes work together.

[Current handoff](../handoff.md) · [Offline reports](../build.md) ·
[Roadmap](../roadmap.md)
