# Run the stock userspace tools

The review tool runs locally with Python 3.11 or later and the standard
library. Make is optional. Run it from the top of the Lumo TV checkout
as a regular desktop user. There is no compile step, network connection
or device setup.

See [Reproduce the M60-D1 changes](reproduce.md) for the short
report and optional local file builder. The [physical observations](../examples/m60-tv.json)
are separate from the emulator CSV files below.

```sh
make reproduce
make review
make review-changes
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
python3 -sB tools/test_stock_review.py
python3 -sB tools/test_m60.py
python3 -sB tools/test_cast.py
```

The six `stock_review.py` commands report the [Settings example](../examples/settings.csv),
the [Menu/Down pairs](../examples/quick-audio.csv),
[controls and services](../examples/controls.csv),
[storage after Settings](../examples/storage-controls.csv),
[storage sessions](../examples/storage-sessions.csv) and the
[rollback checks](../examples/rollback.csv). The last two commands
test the review tool and the optional Cast form with small fixtures.
No command opens an emulator. Reports go to standard output. Keep
private captures outside this checkout.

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
