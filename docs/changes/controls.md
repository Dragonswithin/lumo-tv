# Controls and services on active HDMI-1

The first checks compare one userspace change at a time against the
original panel, launcher and startup script. The two saved service
builds stay in place. Each result comes from a separate, visible,
offline M60-D1 boot with the same 1080p120 RGB source attached after
the initial HDMI-1 title. The guest clock divisor was four. A later
[offscreen comparison](#with-both-installed-files) keeps both
installed changes in its reference.

The [repeat after change 1](storage.md#with-one-step-settings-installed)
uses the same sequence below. It keeps the accepted Settings file and
earlier System menu edits in both guests. Use its own control when
reviewing that [separate export](../../examples/storage-controls.csv).

## What the remote had to do

| Phase | Action | Required result |
| --- | --- | --- |
| First picture | Wait for the input to settle | The receiver advances at 120 Hz and the viewer shows the source chart. |
| Volume | Volume Down and Volume Up | The volume bar and speaker icon show 79 and 80, both unmuted. The chart returns when the bar closes. |
| Top-level rows | Menu and four Down presses | Picture, Audio, Network, Timers and Input Settings appear in order. |
| Submenu | OK | The input list opens with HDMI-1 highlighted. No port is changed. |
| First Back | Leave the list | Focus returns to Input Settings and the full settled frame matches the earlier visit. |
| Second Back | Leave Settings | The chart returns. A cleared menu layer alone is insufficient. |
| Mute and restore | Mute, Volume Up and Volume Down | The indicator shows 80 muted, 81 unmuted, then 80 unmuted. The chart returns again. |

Count eight menu commands and five audio commands. Every menu key
requires a completed IR transmission, a handler and a settled selection.
Every audio command requires its IR transmission and a fresh, stable
speaker icon and bar. The guest must continue servicing its watchdog
after the last chart return. The display queue must be empty.

## Results

The nine settled frames and five volume readings matched across all
four completed boots. Each showed the chart before the first command
and after all three returns. The launcher, daemon and
SmartCast service identities stayed stable within each boot.

| Single change | Startup reads / unavailable | Service readings | Wall seconds | Sleep children | Server parent | Exited records |
| --- | ---: | ---: | ---: | ---: | --- | ---: |
| Control | 69 / 1 | 88 | 178.580 | 10 | `init` | 2 |
| Settings | 72 / 1 | 87 | 176.118 | 10 | `init` | 2 |
| Storage launcher | 70 / 0 | 90 | 182.248 | 0 | `init` | 2 |
| SmartCast startup | 69 / 0 | 90 | 182.074 | 10 | `logwrapper` | 1 |

The control kept the original files. The Settings row uses a fresh boot
after an [early storage exit](storage.md#exclusions-and-cost) stopped
the first attempt. The waiting launcher removed the recurring sleep
child during the observation. SmartCast startup changed the server
parent and removed one exited record. No memory benefit has been
established.

No service reading was missed during the main observation windows.
Both the browser and the Cast shell had private memory in every
successful memory sample (26, 25, 27 and 26 in table order).
The display queue drained and the watchdog continued in all four
guests. Each verified both the saved services after undo and the
complete public installation after cleanup.

## How to read the observations

- The startup reader checks the launcher and daemon identities until
  the first menu key. It reports unreadable samples separately. An
  observed restart or a service exit message excludes the whole boot.
- The longer service observation begins with the initial chart and
  follows the controls through the final return. It requires a span
  of at least 30 guest seconds, the same launcher and child throughout,
  one manager, two servers and the expected process parents. It follows
  only sleep processes that belong to the storage launcher. The two
  periods can overlap, so do not sum their counts.
- A sleep process present before the first successful sample counts
  toward the number seen. The windows vary in length. Raw counts are
  evidence of polling or waiting. They cannot measure CPU savings.
- The [measurements](../../examples/controls.csv) contain a combined
  digest from the nine settled screen captures. Those are the initial
  title, seven Settings screens and the final clear menu layer. A
  separate check compares the preview with the source chart. The
  volume and mute readings use the indicator independently.

## With both installed files

This [separate controls table](../../examples/m60-controls.csv)
starts from the one-step Settings panel and the waiting storage
launcher. It keeps both earlier service fixes, the same menu
resources and a 1080p120 source on HDMI-1. Compare each row
only to this reference.

| Single difference | Startup readings | Service readings | Direct storage readings | Server parent | Exited processes |
| --- | ---: | ---: | ---: | --- | ---: |
| No additional change | 64 | 86 | 491 | `init` | 2 |
| Server replaces its launching shell | 63 | 86 | 490 | `logwrapper` | 1 |

Neither boot missed a reading in these three checks. The nine
screen hashes matched, the chart returned, all 13 inputs worked
and the volume display went from 79 back to 80, muted at 80,
then showed 81 and 80 unmuted. No recurring launcher sleep
process was seen. The [startup proposal](startup.md) changes
supervision without improving the controls.

An extra observation followed the interface and six other program
groups once per nominal guest second. In the supervisor trial,
three of 51 samples showed a fourth browser process. On each
occasion the extra process was a child of an original browser.
All three originals stayed present and the next sample was back
to three. The reference had three throughout 51 samples. The
name and parent cannot tell us what those children did.

```sh
python3 -sB tools/stock_review.py controls examples/m60-controls.csv --candidate startup
```

## Limits

These were short, offline tests. They cannot establish sound at a
speaker, network discovery, paired phone control, streaming, service
restart or clean shutdown. A change could pass this sequence and still
regress one of those functions. The [individual decisions](README.md)
and their remaining tests still apply. The earlier four-boot
comparison excluded shared timer experiments. Later tests of such
experiments apply to disposable guests only.

Use the [offline reports](../build.md#review-one-change) to check a
single candidate. See [Settings](settings.md), [storage](storage.md)
and [startup](startup.md) for their effects and undo evidence.
