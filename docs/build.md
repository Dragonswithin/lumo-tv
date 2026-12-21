# Run the stock userspace tools

For app development, start with [Lumo Home](../home/README.md). Its
automated checks use a virtual Lumo Remote and simulated inputs. The
[input and app manager](../manager/README.md) also has a separate
[PC status window](../manager/README.md#pc-status-view) available
with `make manager-view`. It requires a paired Lumo CLI and PySide6.
The Python tools below review the existing stock baseline.

The review tool runs locally with Python 3.11 or later and the standard
library. Make is optional. Run it from the top of the Lumo TV checkout
as a regular desktop user. There is no compile step, network connection
or device setup.

See [Reproduce the M60-D1 changes](reproduce.md) for the short
report and optional local file builder. The [installation checks](../examples/m60-tv.json)
and [physical follow-up](../examples/m60-tv-followup.json) are
separate from guest measurements. Run these commands to review the
four [physical CPU samples](changes/observations.md#measured-on-the-tv)
and the separate [timed Menu opening](changes/observations.md#opening-delay)
with both changes already active.

```sh
python3 -sB tools/m60_windows.py examples/m60-tv-hdmi5-idle.csv
python3 -sB tools/m60_windows.py examples/m60-tv-hdmi5-repeat.csv
python3 -sB tools/m60_windows.py examples/m60-tv-hdmi5-exit.csv --versus-back examples/m60-tv-hdmi5-back.csv
python3 -sB tools/m60_latency.py examples/m60-tv-menu.json
```

The last command takes the first exposure as the phone's time
origin. The two sets of clock readings put the PC command start
504.303–559.466 ms after that exposure. Subtract those bounds in
reverse order from frame 34 at 1,133.318 ms. Rounding outward
gives 573–630 ms. The [original observation](../examples/m60-tv-followup.json)
keeps its rejected timing empty. The [static picture](../examples/m60-tv-menu.json)
supplied a usable delay for that measurement.

Run `python3 -sB tools/m60_menu_pair.py` to compare the later
[fresh and connected commands](changes/observations.md#fresh-and-connected-menu).
The reader checks [two independent streams](../examples/m60-tv-menu-pair.json),
the shared sample area, both acknowledged keys and the return to the
card. It reports the difference between matching exposures and a wider
range allowing for the preceding frames. The [offline chart](changes/menu-comparison.html)
shows both ranges at three thresholds.

Run `python3 -sB tools/m60_controller.py` for the separate
[PC command comparison](remote.md#faster-pc-commands). The
[record](../examples/m60-tv-controller.json) holds elapsed milliseconds,
relative CPU counts and the number of matching status replies. The
reader rejects mixed inputs, incomplete pairs and incompatible timing
windows. It has no access to a paired controller.

For the full set of offline reports use Make. The 29 completed
cases are the measured part of the [remaining study](changes/next.md#what-was-tested).
Input-history, return and other uncompleted comparisons below
describe accepted file formats. No result is supplied for a case
without a measurement.

```sh
make reproduce
make review
make review-changes
make review-candidates
make test
```

Without Make, run the same commands directly.

```sh
python3 -sB tools/m60_results.py
python3 -sB tools/stock_review.py settings
python3 -sB tools/stock_review.py quick
python3 -sB tools/stock_review.py controls
python3 -sB tools/stock_review.py controls examples/storage-controls.csv --candidate wait
python3 -sB tools/stock_review.py sessions
python3 -sB tools/stock_review.py rollback
python3 -sB tools/m60_trials.py
python3 -sB tools/m60_trials.py --scheduler
python3 -sB tools/m60_trials.py --worker
python3 -sB tools/test_stock_review.py
python3 -sB tools/test_m60.py
python3 -sB tools/test_m60_observe.py
python3 -sB tools/test_m60_latency.py
python3 -sB tools/test_m60_trials.py
python3 -sB tools/test_cast.py
```

The six `stock_review.py` commands report the [Settings example](../examples/settings.csv),
the [Menu/Down pairs](../examples/quick-audio.csv),
[controls and services](../examples/controls.csv),
[storage after Settings](../examples/storage-controls.csv),
[storage sessions](../examples/storage-sessions.csv) and the
[rollback checks](../examples/rollback.csv). The test commands exercise
the reports, shell probes, camera clock arithmetic and Cast form with
local fixtures.
No command opens an emulator. Reports go to standard output. Keep
private captures outside this checkout.

## Compare the remaining candidates

`make review-candidates` joins [idle activity](../examples/m60-activity.csv)
to [Menu and dismissal times](../examples/m60-dispatch.csv). The
`stock` reference in these two files includes both accepted changes.
Keep it separate from the older panel and launcher comparisons. These
are headless emulator trials with the same M60-D1 profile, 11.0.120.1-1,
HDMI-1 and clock divisor four. See the [decision record](changes/next.md)
and the [read-only observations](changes/observations.md).

For another matched export place the two same-named CSV files in one
private folder and run `python3 -sB tools/m60_trials.py /path/to/folder`.
Use one build and checkpoint per folder. Both headers must match the
examples. Only include complete, healthy, restored trials. A failed
run belongs in a separate exclusion record.

- `signal` is `empty` or `1080p120`. A video record requires the
  visible chart before Menu and after each dismissal. For each
  `first_close` order, signal and run include its own reference. Keep
  `variant` and `run` constant within a boot. Number separate runs
  of the same variant from one. Never pair runs using row position.
- Activity rows are five nominal guest seconds each. Record five
  windows on the empty input. For video take nine, including three
  successive windows after each of the first two dismissals. Save
  elapsed host time in `wall_ms`, scheduled thread time in ms,
  voluntary switches and callback counts. `quiet` counts the subset
  of `main` calls taking the no-change branch. `power`, `no_signal`
  and `updates` are independent counters.
- Keep four opening rows in key order. `queue_ms` measures request
  to handler. `drawing_ms` measures handler to the complete Picture
  frame. `total_ms` spans both, with at most 1 ms difference from
  separate rounding. `close_queue_ms` and `close_draw_ms`
  split the dismissal in the same way. `close_ms` spans dismissal
  to the matching primary frame. On video also verify the chart
  independently.
- Compare the first opening separately. The report takes the median
  of openings two through four for each column. Scheduled CPU time
  and wall time have different clocks. Do not convert Menu timings
  by dividing by four.

### Can a quick Down reach Audio?

```sh
python3 -sB tools/m60_trials.py --rapid
```

The [rapid input rows](../examples/m60-rapid.csv) keep four trips
per boot. Each starts when the virtual controller queues Menu.
`down_ms` marks when it can accept Down after the Menu handler
and transmission complete. `audio_ms` marks the complete Audio
row. Both are host wall milliseconds from that same start. An early
Down can arrive before the first matching Picture frame. Measure
the intended row directly.

Up must restore Picture. On active HDMI-1, Exit, Back, Exit and
Back return to the chart. Without a source each trip ends with
Exit and a confirmed No Signal title. The first trip stands alone.
The reported gap and repeat time are separate medians of the
three further trips. Compare each case with its own reference
under the same input condition.

### Where the Menu delay occurs

```sh
python3 -sB tools/m60_trials.py --infrared
```

The [controller records](../examples/m60-infrared.csv) use the same
input, signal, first dismissal, reference, round and clock as each
matching dispatch table. Each block has ten keys. Four open Settings,
four dismiss it, and Down and Up check navigation. Direct input
selections before these ten keys are outside the timed sequence.

The first two time columns are the controller's two decoded-key
messages. The first Exit-first HDMI-1 run counted both messages
and timed only the first. A blank second time is intentional.
`max_gap_ms` is the largest interval between samples for that key.
The transmission time measures completion at the virtual remote.
`window_prior_ms` is the last sample with no new window-manager entry.
`window_ms` and `handler_ms` measure the first observed window-manager
and TV handler entries. If the second report falls between the two
window samples, the order is unresolved. Times are host wall milliseconds
from queuing the key. The frame is the first matching primary surface.
The controller and frame times can occur in either order.

The reader checks two messages, four window entries, a single TV
handler and the matching opening and closing times. Group medians
include the first opening. The counters give routine entries without
arguments. They do not identify a press or release, or prove the
reason the TV waited. The [camera check](changes/observations.md#opening-delay)
uses the PC client and a separate clock.

### HDMI-5 and signal history

Keep the settings measurements after the second visit to HDMI-5 in
`m60-revisit-activity.csv` and `m60-revisit-dispatch.csv`. Use
`python3 -sB tools/m60_trials.py --revisit` in the project root.
The schema matches the HDMI-1 tables. Here only 1080p120 on HDMI-5
is accepted. Select the empty fifth port, return to empty HDMI-1
and select empty HDMI-5 again. Hold the three titles for at least
eight nominal guest seconds each. Attach the source on the last
title. Check both the video receiver and the visible chart. Exclude
the three selection keys from Settings timings.

The [signal and restart report](../tools/m60_sources.py) reads a
different table. Use `python3 -sB tools/m60_sources.py` with the
optional path to another `m60-sources.csv`. Each row describes
one five-second idle window. Each case needs its own control. Use
the same clock, healthy storage and watchdog checks as above.

- `states` follows nine stops. The first four are empty HDMI-1,
  empty HDMI-5, then both again. Supply the source, blank and wake
  the screen, disconnect and reconnect. `latency_ms` for each of
  these five actions measures host wall time from the request to
  the start of the final confirmed interval. Checks are about 500
  wall ms apart. On disconnect, `release_ms` and `title_ms` record
  the first observed release with black fill and the first matching
  No Signal title. The latter can precede a sustained match.
- `restart` has two boots sharing one guest disk. Start on HDMI-1,
  select empty HDMI-5 and use keypad standby. The second boot
  must return to HDMI-5 without a key. Observe this initial title,
  then select empty HDMI-1 and return to empty HDMI-5. Hold each
  of the three titles for eight nominal guest seconds before
  attaching video. Take three windows on each boot and check the
  parent and exited records for at least 30 nominal guest seconds.
  Only the last row per boot has the
  supervisor, counts and times. `request_ms` and `off_ms` both start
  at the keypad press. One ends at the OS request, the other at
  controller power removal. Both use host wall time.
- `--remembered` reads one extra interval on the second boot.
  After two nominal guest seconds on the saved empty title, observe
  five seconds before pressing any key. `hold_ms` is the entire
  initial hold in host wall milliseconds. `input1_ms` and `input5_ms`
  record the later holds after each selection. Keep this single
  window separate from the three earlier and three later readings.
  Compare main calls per interval, since the sample sizes differ.
  No timing in this comparison describes a source present at boot.
- Display counts apply to the three active video stages and to the
  second boot as a whole. `chart` and `black` count sampled viewer
  choices with a confirmed receiver. `retained` counts observations
  with the secondary plane closed and its pixels still latched.
  `retained_black` counts the intersection with a black preview.
  `open` and `unknown` count enabled and ambiguous observations.
  Any remaining samples had an inactive plane. These counts can
  include settling time and are neither screen durations nor frame
  rates. Keep missing evidence blank.

### What happened while the signal changed?

```sh
python3 -sB tools/m60_sources.py --changes examples/m60-input-changes.csv
```

The eight transition rows per signal trial cover the three input
keys, connection, blanking, wake, loss and reconnection. Start
counting when the request is issued. Stop at the first sample in
the interval that qualified as settled. The later idle window is
separate. `span_ms` and the largest sampling gap `gap_ms` use
emulator wall time. For the five cable and screen requests the
spans must match `latency_ms` in the source table.

`main` counts entries into the main background job. `quiet`
counts entries to its no-change branch. Sampled counters have
separate boundaries. A single count difference cannot establish
a pending action. If the main job ran, the final four columns bound
its first and last observed entries. Blank bounds mean it was
not observed. The pause and resume blocks request a change for
this job. The timer-change block serves several jobs. A request
does not establish the resulting timer state, and requests in
the same observation interval have no known order.

### Which programs used CPU?

Run `python3 -sB tools/m60_components.py` with the optional path to a
folder containing `m60-sources.csv` and `m60-components.csv`. Each
signal window has nine matching program rows. The group totals
include all leaders and their current threads. `cpu_ms` is scheduled
guest time and `busiest_ms` is the largest single thread contribution.
`active` counts threads that advanced. `voluntary` counts voluntary
switches across the group. Do not add the separately observed
interface threads to the interface total.

`busiest_switches` belongs to the thread that used the most CPU.
`peak_switches` is the largest switch count on any one thread in
the same group. `peak_cpu_ms` gives that thread's CPU time. Break
ties using the other measurement. Each window selects its own
leaders. Frequent switches and high CPU can come from different
threads. There are no recorded thread names, arguments or addresses
in these rows. A switch count alone cannot identify a busy loop.

The two sample costs, `first_ms` and `last_ms`, are host scan times.
An incomplete read, changing membership, regressed runtime, absent
program or scan over 100 ms leaves all counters blank for the affected
group. The report shows how many windows were readable in place
of an incomplete mean. This short sample misses work by processes
that appear and disappear between observations. It cannot estimate
wall time saved or the contribution of an external client.

### Checking the new undo records

Run `python3 -sB tools/m60_trials.py --reversals` to check the
[eight independent records](../examples/m60-reversals.csv).
These use the reconstructed system with both accepted changes.
Use the earlier `rollback` report only for its own reference.

`file_bytes` is the original and final length. `changed_positions`
counts the offsets at which the experimental file differs.
`normal` and `interrupted` describe return to the complete
reference system after a successful verification and after an
exception raised at that point. `rejected_inputs` counts three
invalid starting files per experiment. The reader flags an incomplete
reversal or a missing rejection. Wrong file sizes, unknown experiments,
duplicate rows and missing cases invalidate the table. This report
does not open firmware or perform the changes.

### Independent ARM timer clients

The isolated timer report in `make review-candidates` uses
[m60-timers.csv](../examples/m60-timers.csv). These are isolated
ARM user-mode processes. They do not include TV startup or a video
source. Do not use the full-system clock divisor. Each of the eight
runs per case tests one implementation. The second group of four
runs reverses the first order. Every row in a run describes one
requested timer period on the same worker.

Keep `duration_us`, `process_cpu_us` and `voluntary` constant across
the periods within a run. These are whole-process totals. Use them
once. The `main` test uses 5.2 seconds and the `short` test uses
2.5 seconds. `calls` and the minimum, upper middle, lower 95th
percentile and maximum gaps in microseconds are per period. Only
adjacent callbacks within the sample count toward gap statistics.
The five lifecycle fields describe the first timer's pause, resume,
individual pause, resume with a trigger and deletion. Paused or
deleted timers must stay quiet. Both resume phases must deliver
callbacks. See the [interpretation](changes/timer.md).

For the [named worker follow-up](../examples/m60-workers.csv),
use `python3 -sB tools/m60_trials.py --worker`. The additional
`worker` column is the label supplied to a synthetic ARM client.
For each of `APPBGThread` and `LumoTiming`, run both sets of jobs,
each in the order `stock`, `scoped`, `scoped`, `stock`. Number
them 1 through 4 within that combination of name and jobs. Compare
the same jobs under both names before attributing a change to
the selected worker. Check the [callback counts](changes/timer.md#restricting-the-adjustment-to-one-worker)
even when CPU use falls.

For the [short-wait control](../examples/m60-ordinary.csv), use
`python3 -sB tools/m60_trials.py --ordinary`. This repeats those
same workloads and worker names with `guard` in place of `scoped`.
Each has its own reference. Keep both series separate. The extra
condition looks at the computed remaining time, which can be
shorter than the requested period.

### Read a service result

```sh
python3 -sB tools/m60_services.py examples/m60-services.csv
```

The [service file](../examples/m60-services.csv) has one row per
settled interval. `survey` and the elapsed control (`standby`) need
just the initial interval. The elapsed control waits 39 guest seconds
without a service request before asking for standby. Other
experiments record `stable`, `stopped`, then `started`. The reference
and the shell replacement use separate boots of the same case. The
five [optional services](changes/services.md) use the original
supervisor only. Keep the physical costs file separate.

- `readings` counts samples after a settling delay. `states` counts
  consecutive runs of the same process set and ownership. More than
  one means there was a change even if the final state looks correct.
  Process counts describe the last reading of that interval.
- `target` counts managers or the selected optional group. `kept`
  and `new` partition it by identity relative to the initial group.
  `through` checks that the relevant survivors of the stop remained
  present after restart. `server_kept` counts original server
  identities. `other_kept` and `ui_kept` compare peers and the main
  interface respectively.
- `browser` and `cast` count the original members at the first
  settled interval. Their `_peak`, `_kept` and `_same_end` fields
  include transitions outside the settled intervals. They give
  the highest count, fewest original members seen at one reading
  and whether the last set was identical. These are per-boot
  fields repeated on each row. A temporary extra process appears
  in the report even when all original members survived. No
  count demonstrates a working playback session.
- `owner` is the parent of the manager's server. An incomplete chain
  leaves exited-child counts blank. Missing private page readings
  also stay blank. The per-boot watchdog and sampling counts repeat
  on each row. Use them only once. `after_start` checks for a later
  watchdog request. It is blank for the survey.
- For provisioning and the Amazon helper, `companions` records
  the related sleep child or launcher. `linked` counts confirmed
  parent relationships and `companion_kept` counts original
  identities still present. Keep `companion_kib` separate from
  `private_kib` for the target. Other cases leave these fields blank.
- `exercise` records a confirmed ordinary cycle or the specific
  additional condition tested. `unconfirmed` keeps an unsuccessful
  outcome visible. A reported **HOLD** is a completed observation
  with a failed condition. Malformed records fail validation.
  A match cannot establish remote or streaming compatibility.
- `missing` and `early` record launch attempts after the injected
  failure in `before_stop` and `after_stop`. A retry before the stop
  contradicts the original prediction that the manager would remain
  absent. `first_retry_ms` starts when the test chose the substitute
  and includes its running time. It is measured in guest ms and
  stays blank if there was no early retry.
- In `finish` only, the second and third windows follow a single
  request for the serving process to exit. No manual restart occurs.
  Verify the new manager, replacement server, surviving server and
  second local reply independently.

## Compare Settings

Pass a redacted stock research export directly. To review just one
comparison, select its exact name.

```sh
python3 -sB tools/stock_review.py settings examples/settings.csv
python3 -sB tools/stock_review.py settings examples/settings.csv --comparison "video1 current"
python3 -sB tools/stock_review.py settings examples/empty-settings.csv
python3 -sB tools/stock_review.py settings examples/hdmi5-repeat.csv
python3 -sB tools/stock_review.py settings examples/hdmi5-repeat.csv --comparison "video5late current"
python3 -sB tools/stock_review.py settings examples/hdmi5-repeat.csv --comparison "video5return current"
```

The [example](../examples/settings.csv) keeps timing, idle CPU and
input details from four completed emulator boots. They used
SmartCast 11.0.120.1-1 at clock divisor four. Each input had one
original panel and one candidate boot. Keep firmware and clock settings
consistent when preparing a comparison. The
[empty HDMI-1 pair](../examples/empty-settings.csv) reports the time
to return to the No Signal title. The [HDMI-5 follow-ups](../examples/hdmi5-repeat.csv)
used the newer emulator. `video5b current` reversed the panel order.
`video5late current` connected video immediately after selecting empty
HDMI-5. `video5return current` waited until the second visit to empty
HDMI-5. Only that last pair showed video in the diagnostic viewer.
Each comparison keeps its own original panel reference.

| Field | Meaning |
| --- | --- |
| `comparison` | Pair identifier. The tool never combines rows from different comparisons. |
| `port`, `signal`, `connection` | HDMI-1 through HDMI-5, source mode and when the source was attached. An `empty` input measures the No Signal screen. |
| `services` | Service baseline. In the example `current` means both previously measured service builds were present. See [the baseline](apps.md#existing-service-changes). |
| `variant` | `stock` and `short` are the original and shorter Settings transitions. The tool ignores unrelated variants such as `timer`. |
| `preview` | What the viewer actually displayed. Only `source chart` in both active runs confirms video return. A `no signal title` on an empty input is a separate observation. |
| `first_ms` | Wall milliseconds from Menu to the first complete Picture frame. |
| `second_ms`, `third_ms`, `fourth_ms`, `repeat_median_ms` | Three later openings and their median. Exclude the first opening. |
| `exit_1_ms`, `back_1_ms`, `exit_2_ms`, `back_2_ms`, `close_median_ms` | Four dismissals and their median. Time to a clear menu layer for active video or to the restored No Signal title on an empty port. |

For each panel the report shows the full range of the three repeats
alongside their median. These presses came from one boot. Treat the
range as the observed spread, without inferring statistical significance.
The tool verifies both medians from the individual timings. It checks
port, signal, connection order, services and any supplied `firmware`,
`emulator`, `harness`, `dismissals` and `divisor` fields within a pair.
The examples pin both the emulator and the stock harness. Incomplete
groups are counted separately. If there is no complete pair the
command reports an error.

The following optional fields add context. A blank measurement stays
unknown. The report includes a metric only when both rows supply it.

- `down_ms` and `up_ms` are single key timings after the panel opened,
  separate from pressing Down immediately after Menu.
- `idle_windows` counts nominal five-second guest intervals. A comparison
  requires the same positive number of intervals on each boot.
- `ui_initial_ms` gives UI thread CPU time before the first Menu press.
  `ui_cpu_mean_ms` and `bg_cpu_mean_ms` give the mean UI and background
  CPU time per window. These are guest CPU milliseconds. Do not compare
  them directly with the wall times for key presses or TV CPU shares.

A negative percentage means a shorter wait. **HOLD** means the
source was black or unverified in at least one condition. The report still
prints the timings. See [HDMI and Settings](hdmi.md) for measurement
limits and the separate Menu/Down result.

## Review one change

`make review-changes` runs five reports without a TV. A report
summarizes evidence already collected. It cannot apply or undo any
change.

```sh
python3 -sB tools/stock_review.py quick --comparison "active rapid"
python3 -sB tools/stock_review.py quick --comparison "empty rapid"
python3 -sB tools/stock_review.py controls --candidate panel
python3 -sB tools/stock_review.py controls examples/storage-controls.csv --candidate wait
python3 -sB tools/stock_review.py sessions
python3 -sB tools/stock_review.py rollback --candidate panel
```

The [quick selection export](../examples/quick-audio.csv) measures
Menu to the exact Audio frame. It uses the same conditions, variant
and four opening fields as Settings. It also needs a firmware and
emulator revision, divisor, four slash-separated `dismissals`, four
`confirmed_pairs` and four `visible_returns`. An incomplete key pair or
missing video or title invalidates the observation. The report shows
a first-use regression separately from the median of the next three.

The [controls export](../examples/controls.csv) is specific to the
[active HDMI-1 sequence](changes/controls.md). It compares each of
`panel`, `wait` and `startup` with `stock` independently. Record one
boot per row. Keep the firmware, emulator, harness, clock, source and
service fields identical. Use one file for each matched series.

- `keys` counts 13 confirmed inputs. `menu_frames` is the SHA-256 of the
  nine binary frame digests in order. `volume` records five bar readings,
  separated by slashes with `m` marking a muted speaker. `returns`
  counts three chart returns after the initial chart. `watchdog` and
  `stable_services` must each be `yes`.
- `startup_reads` and `startup_missed` cover the early identity check.
  `samples`, `missed`, `seconds` and `max_gap` describe the main service
  observation. Use wall seconds for both times. The windows overlap.
  The main observation needs 50 or more readings over at least 30
  nominal guest seconds, with gaps under two nominal guest seconds.
- `owner` identifies the manager server’s parent. `exited` counts the
  two tracked types of exited child. `sleep_samples` and `sleep_children`
  count readings with the launcher's sleep child and distinct sleep
  children respectively. `launcher_ms` is the launcher's CPU time.
  `child_ticks` is the separate change in ticks credited to children.

The [second controls export](../examples/storage-controls.csv) compares
the storage launchers with one-step Settings and the earlier System
menu edits present on both boots. Here `stock` means the original
**launcher**. Keep these rows separate from the original panel study.

- `baseline` names the common starting system. Its value must agree on
  both sides. If either row includes direct child counts, both rows
  need all six fields below.
- `direct_reads` counts readable parent and child checks from service
  entry. `direct_missed` counts unknown results. Do not add either to
  the overlapping startup and main counts.
- `absent_reads` and `duplicate_reads` must both be zero. There must
  be one identity in each of `daemon_identities` and `launcher_identities`.
  A replacement fails even if the final screens match. Sampling can
  miss a short event between checks.

The [storage sessions export](../examples/storage-sessions.csv) uses
a separate pair of offline guests at the empty HDMI-1 checkpoint.
Match the firmware, emulator, harness, divisor, services and baseline.
Use one `stock` and one `wait` row. Include the six direct child
fields above, covering daemon entry through the virtual power press.

- `session_reads` and `session_missed` count readable and missed
  checks of the daemon's own workers. `workers` records transitions
  as `0/1/0/2/0`. Zero means no live worker and 1 and 2 are distinct
  identities in order of appearance. No process IDs are needed.
- `writes`, `matches` and `closed` require one successful write, two
  byte-for-byte reads and two completed disconnects. The second
  process only reads.
- Record `first_seen`, `first_gone`, `second_seen`, `second_gone`,
  `press`, `request` and `off` in increasing host wall seconds from
  boot. The last three mark the virtual power key, TV request and
  controller removing power. Require one `power_cycles` event, at
  least two `watchdog_requests` and `yes` for `offline` and `healthy`.
  These checks stop at standby. See the [storage record](changes/storage.md)
  for the limits of the client and the earlier exclusions.

The [rollback export](../examples/rollback.csv) has one record per
candidate and condition. Choose `panel`, `wait`, `startup` or `timer`.
`file_bytes` and `changed_positions` must agree between `normal` and
`interrupt`. Each row records whether the prior services, system digest
and entire card were restored. Missing or failed checks show **HOLD**.
A pass describes cleanup on that disposable disk. Read the
[change record](changes/README.md) for scope, limits, failed runs and
the separate decision on each candidate.

## Review a process sample

Try the [synthetic process example](../examples/processes.csv) first.
It represents five processes over 4,000 CPU ticks. Four kept the same
identity. The menu used 2% of the total and one process restarted.

```sh
python3 -sB tools/stock_review.py runtime examples/processes.csv --total-ticks 4000
```

For a saved observation, supply its CSV and set `--total-ticks` to the
change in CPU ticks across all cores for that interval, including idle
ticks. Use the whole system's total even for a subset of processes.
For example, the December 19 capture in [apps and services](apps.md)
used 242,597 ticks.

Provide these named columns, one row per group and process name.

```csv
group,process,count,matched_all_samples,self_ticks,reaped_child_ticks,pss_before_kib,private_before_kib,pss_after_kib,private_after_kib
```

- `count` is the number of processes represented by the row.
  `matched_all_samples` counts the same identities across all readings.
  If the counts differ, leave both CPU fields blank. The report shows
  dashes for those entries. Zero means a measured zero.
- `self_ticks` covers user and system time of the processes themselves.
  `reaped_child_ticks` records exited children credited to their parent.
  The report sorts by direct CPU use and keeps the two percentages
  separate. A child can accumulate time before the sample begins.
  Use disjoint rows for direct CPU time. Their total cannot exceed the
  measured interval.
- Memory fields are nonnegative KiB values for both endpoints. The
  report shows ending proportional set size (PSS), its change and the
  ending private memory for each row. It also totals each measure.
  Private pages already contribute to PSS. Do not add the two.

Use UTF-8 CSV with a header. Quote labels containing commas. Remove
account information, addresses, serial numbers and other identifying
details before review. This tool does not redact arbitrary input.
The input formats accept reordered columns and additional named
fields. Duplicate headers, missing required fields, inconsistent values
or an empty comparison return status 2. A completed report returns zero
and does not authorize a TV change.
