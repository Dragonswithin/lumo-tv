# Playback and Cast on the existing TV

**This page is from the time when SmartCast still ran on the TV.** Lumo now has
its own base and [Google's receiver](changes/cast.md) as an extra, and movies
are to go through [the chip's decoder](changes/graphics-review.md#the-chips-decoder-and-the-memory-guard).

The plan at that time was to keep SmartCast's built-in receiver, media services,
decoder, audio routing and display controls, and to improve the userspace
around them.

The [input and app manager](changes/manager.md) models a foreground
app separately from the launch reply. Even a ready app does not
establish playback. Verify a moving picture, audio and controls
separately before considering a receiver change.

## Built-in Google Cast

Saved observations on one M60-D1 show the controller, receiver launcher
and Cast processes running under the existing OS. Some are quiet when
HDMI is selected. That is insufficient evidence that they can be
removed. Keep local discovery, the receiver and playback controls
available when evaluating changes to background services.

Use previously recorded results for the behavior a candidate could
affect. Distinguish each observation below.

| Behavior | What counts |
| --- | --- |
| Discovery | An ordinary sender finds the built-in receiver from the expected input or Home state. |
| Playback | The chosen title starts on the TV. Record the delivered format separately from the source format. |
| Control | Pause, resume, seek, volume and reconnection behave as expected for the sender. |
| Return | Stopping playback restores the prior input or screen with no stale audio or video. |

A working remote or an app's own playback session cannot confirm Cast.
A process list identifies resident software. It cannot certify a working
stream. Keep unresolved receiver behavior marked unknown.

The [optional Cast form](../tools/cast-report.toml) records evidence for
a specific receiver-related change. Its [checker](../tools/check_cast.py)
checks report completeness for two distinct sender apps. A passing
form still needs human review. It is separate from the offline
performance report and grants no permission to test the physical set.

For an existing redacted record, point `LUMO_CAST_REPORT` at the local
TOML file, set `LUMO_BUILD_ID` to the build identifier in the record
and run `python3 -sB tools/check_cast.py`. The blank form intentionally
fails. The [offline tests](build.md) use synthetic records.

## Picture and sound

Preserve the selected input, signal mode, picture settings, audio
output and user preferences. A menu transition should not change
volume or mute. Compare returning to an active picture with returning
to No Signal. In the [HDMI-5 comparison](hdmi.md), the menu cleared
and the viewer still showed black. A separate [layer check](hdmi.md#why-the-hdmi-5-preview-went-black)
showed an active source beneath a black overlay on the original panel.
After [revisiting HDMI-5](hdmi.md#revisiting-hdmi-5) before connecting
the source, both panels returned to the chart at every sampled stop.
A healthy receiver cannot establish what the viewer saw.

In four [offline control checks](changes/controls.md), the volume
bar and speaker icon returned to 80 unmuted. The guest browser and
Cast shell had private memory in every successful sample. These checks
confirm that the indicator responded and both processes were present.
Audible output and playback from a phone require different evidence.

An emulator timing, a source label and a measured panel output answer
different questions. In particular, a 1080p120 HDMI input says nothing
about a streaming service's 4K HDR playback, audio synchronization or
availability. Keep service-specific capabilities separate and retain
the working playback stack.

[Application changes](apps.md) · [Remote controls](remote.md) ·
[What may change and when](board.md)
