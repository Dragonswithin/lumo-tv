// SPDX-License-Identifier: GPL-2.0-or-later
//! Measurements for the local owner socket, in memory for this base process.
//! No sampling thread, frame contents or individual event history.
use crate::clock::kernel;
#[cfg(test)]
use crate::pace::STALL;
use crate::pace::{Cost, Panel, Steps, Work};
use crate::refresh::{Moment, PICTURE};
use lumo_line::json::Value;
use std::io::Result;
use std::time::{Duration, Instant};

impl Work {
    fn report(self) -> Value {
        Value::Object(vec![
            ("count", self.count.into()),
            ("between_us", self.between.into()),
            ("paint_us", self.paint.into()),
            ("free_us", self.free.into()),
            ("write_us", self.write.into()),
            ("slot_us", self.slot.into()),
            ("post_us", self.post.into()),
            ("sync_us", self.sync.into()),
            ("core_zero", self.zero.into()),
            ("unknown_core", self.unknown.into()),
        ])
    }
}

impl Cost {
    fn fields(self, count: &'static str) -> Vec<(&'static str, Value)> {
        vec![
            (count, self.count.into()),
            ("total_us", self.total.into()),
            ("worst_us", self.worst.into()),
            ("stalls", self.stalls.into()),
        ]
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Display {
    failed: i64,
    cost: Cost,
}

impl Display {
    fn fields(self) -> Vec<(&'static str, Value)> {
        vec![
            ("exchanges", self.cost.count.into()),
            ("failed", self.failed.into()),
            ("display_us", self.cost.total.into()),
            ("worst_display_us", self.cost.worst.into()),
            ("display_stalls", self.cost.stalls.into()),
        ]
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Burst {
    gaps: Cost,
    missed_one: i64,
    missed_two: i64,
}

impl Burst {
    fn add(&mut self, gap: Duration) {
        self.gaps.add(gap);
        if gap >= PICTURE + PICTURE / 2 {
            self.missed_one = self.missed_one.saturating_add(1);
        }
        if gap >= PICTURE * 2 + PICTURE / 2 {
            self.missed_two = self.missed_two.saturating_add(1);
        }
    }

    fn report(self) -> Value {
        let mut fields = self.gaps.fields("intervals");
        fields.extend([
            ("missed_one", self.missed_one.into()),
            ("missed_two", self.missed_two.into()),
        ]);
        Value::Object(fields)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Path {
    Canvas,
    Motion,
    Video,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Timing {
    pub(super) scene: Cost,
    cpu: Display,
    gpu: Display,
    draw: Cost,
    skipped: i64,
    previous: Option<(Path, Instant)>,
    burst: Burst,
    gpu_burst: Burst,
    /// The movements of both paths together.
    pub(super) panel: Panel,
}

impl Timing {
    /// Count cadence only between successive exchanges of the same path.
    /// An unchanged canvas may still refresh the hidden buffer. `panel`
    /// has to be up to date: the driver may answer before the refresh or
    /// 10 ms after it, so only the refresh itself tells the distances.
    pub(super) fn exchange(
        &mut self,
        path: Path,
        draw: Duration,
        start: Instant,
        completed: Instant,
        result: Result<bool>,
    ) -> Result<()> {
        let display = if path == Path::Canvas {
            &mut self.cpu
        } else {
            &mut self.gpu
        };
        match result {
            Err(error) => {
                self.previous = None;
                display.failed = display.failed.saturating_add(1);
                return Err(error);
            }
            Ok(false) => {
                self.skipped = self.skipped.saturating_add(1);
                return Ok(());
            }
            Ok(true) => {}
        }
        display.cost.add(completed.saturating_duration_since(start));
        let burst = match path {
            Path::Canvas => {
                self.draw.add(draw);
                &mut self.burst
            }
            Path::Motion => &mut self.gpu_burst,
            Path::Video => {
                self.previous = None;
                return Ok(());
            }
        };
        let taken = self.panel.last.map_or(completed, Moment::middle);
        if let Some((previous, last)) = self.previous.replace((path, taken))
            && previous == path
        {
            burst.add(taken.saturating_duration_since(last));
        }
        Ok(())
    }

    /// Use the view's request for another picture, never a timeout on
    /// actual delivery. A stall in a continuing animation must count.
    pub(crate) fn follow(
        &mut self,
        now: Instant,
        next: Option<Instant>,
        web_pending: Option<bool>,
    ) {
        let moving = match (self.previous, web_pending) {
            (Some((Path::Motion, _)), Some(pending)) => pending,
            _ => next.is_some_and(|at| at.saturating_duration_since(now) <= PICTURE),
        };
        if !moving {
            self.previous = None;
        }
    }

    pub(crate) fn report(&self) -> Value {
        let mut cpu = self.cpu.fields();
        cpu.extend([
            ("skipped", self.skipped.into()),
            ("draw_us", self.draw.total.into()),
            ("worst_draw_us", self.draw.worst.into()),
            ("draw_stalls", self.draw.stalls.into()),
        ]);
        Value::Object(vec![
            ("scene", Value::Object(self.scene.fields("count"))),
            ("cpu", Value::Object(cpu)),
            ("gpu", Value::Object(self.gpu.fields())),
            ("burst", self.burst.report()),
            ("gpu_burst", self.gpu_burst.report()),
            ("steps", steps(self.panel.steps)),
            (
                "canvas",
                Value::Object(vec![
                    ("one", self.panel.canvas.one.report()),
                    ("held", self.panel.canvas.held.report()),
                    ("late", self.panel.canvas.late.report()),
                    ("long", self.panel.canvas.long.report()),
                ]),
            ),
            (
                "slide",
                Value::Object(vec![
                    ("cleared_rows", self.panel.slide.cleared_rows.into()),
                    (
                        "prepare",
                        Value::Object(self.panel.slide.prepare.fields("count")),
                    ),
                    (
                        "preview",
                        Value::Object(self.panel.slide.preview.fields("bands")),
                    ),
                    ("rows", Value::Object(self.panel.slide.rows.fields("count"))),
                    ("post", Value::Object(self.panel.slide.post.fields("count"))),
                    ("sync", Value::Object(self.panel.slide.sync.fields("count"))),
                ]),
            ),
            ("panel", panel(self.panel)),
        ])
    }
}

/// How many refreshes there were between the pictures of a movement.
fn steps(steps: Steps) -> Value {
    Value::Object(vec![
        ("one", steps.one.into()),
        ("two", steps.two.into()),
        ("more", steps.more.into()),
        ("uneven", steps.uneven.into()),
        ("late", steps.late.into()),
    ])
}

/// One of the panel's refreshes on the kernel's monotonic clock, and how far
/// off that may be. The count of the display's interrupts can confirm it.
fn panel(panel: Panel) -> Value {
    let us = |time: Duration| i64::try_from(time.as_micros()).unwrap_or(i64::MAX);
    let mut fields = vec![("doubts", panel.doubts.into())];
    if let Some(last) = panel.last
        && let Some(at) = kernel::since_start(last.middle())
    {
        fields.push(("refresh_us", us(at).into()));
        fields.push(("within_us", us(last.width() / 2).into()));
    }
    Value::Object(fields)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{settings::Settings, tv::Tv};
    use serde_json::json;
    use std::io::Error;

    #[test]
    fn private_read_only_counts_successful_work_on_each_path() {
        let now = Instant::now();
        let mut tv = Tv::new(Settings::read(""), now);
        tv.timing.scene.add(Duration::from_micros(59_999));
        tv.timing.scene.add(STALL);
        let mut flip = |path, draw, us, result| {
            tv.timing.exchange(
                path,
                Duration::from_micros(draw),
                now,
                now + Duration::from_micros(us),
                result,
            )
        };
        flip(Path::Canvas, 11, 18, Ok(true)).unwrap();
        flip(Path::Canvas, 90_000, 50, Ok(false)).unwrap();
        assert!(flip(Path::Canvas, 70, 60_000, Err(Error::other("write"))).is_err());
        flip(Path::Motion, 80, 60_000, Ok(true)).unwrap();
        assert!(flip(Path::Motion, 98, 99_000, Err(Error::other("exchange"))).is_err());
        flip(Path::Canvas, 60_000, 6, Ok(true)).unwrap();

        tv.timing
            .panel
            .slide
            .prepare
            .add(Duration::from_micros(234));
        tv.timing
            .panel
            .slide
            .preview
            .add(Duration::from_micros(900));
        tv.timing.panel.slide.cleared_rows = 360;
        tv.timing.panel.slide.rows.add(Duration::from_millis(18));
        tv.timing.panel.slide.rows.add(Duration::from_millis(61));
        tv.timing
            .panel
            .slide
            .exchange(false, Duration::from_millis(22));
        tv.timing
            .panel
            .slide
            .exchange(true, Duration::from_micros(1300));
        tv.timing.panel.canvas.late = Work {
            count: 2,
            paint: 14000,
            zero: 1,
            ..Work::default()
        };
        let plain = json!({"count":0,"between_us":0,"paint_us":0,"free_us":0,"write_us":0,
                           "slot_us":0,"post_us":0,"sync_us":0,"core_zero":0,"unknown_core":0});
        let mut changed = plain.clone();
        changed["count"] = json!(2);
        changed["paint_us"] = json!(14000);
        changed["core_zero"] = json!(1);
        let ask = r#"{"order":"graphics"}"#;
        let (answer, action) = tv.answer(ask, now);
        assert!(action.is_none());
        assert_eq!(answer, tv.answer(ask, now).0);
        assert_eq!(answer.len(), 2);
        assert_eq!(answer[1], r#"{"done":"graphics"}"#);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&answer[0]).unwrap(),
            json!({"graphics": {
                "scene": {"count":2, "total_us":119999, "worst_us":60000, "stalls":1},
                "cpu": {"exchanges":2, "failed":1, "skipped":1, "draw_us":60011,
                        "worst_draw_us":60000, "draw_stalls":1, "display_us":24,
                        "worst_display_us":18, "display_stalls":0},
                "gpu": {"exchanges":1, "failed":1, "display_us":60000,
                        "worst_display_us":60000, "display_stalls":1},
                "burst": {"intervals":0, "total_us":0, "worst_us":0, "stalls":0,
                          "missed_one":0, "missed_two":0},
                "gpu_burst": {"intervals":0, "total_us":0, "worst_us":0, "stalls":0,
                          "missed_one":0, "missed_two":0},
                "steps": {"one":0, "two":0, "more":0, "uneven":0, "late":0},
                "canvas": {"one": plain, "held": plain, "late": changed, "long": plain},
                "slide": {
                    "cleared_rows":360,
                    "prepare":{"count":1,"total_us":234,"worst_us":234,"stalls":0},
                    "preview":{"bands":1,"total_us":900,"worst_us":900,"stalls":0},
                    "rows":{"count":2,"total_us":79000,"worst_us":61000,"stalls":1},
                    "post":{"count":1,"total_us":22000,"worst_us":22000,"stalls":0},
                    "sync":{"count":1,"total_us":1300,"worst_us":1300,"stalls":0}
                },
                "panel": {"doubts":0}
            }})
        );
    }

    #[test]
    fn count_stalls_through_unchanged_ticks_but_never_across_idle_or_gpu() {
        let mut t = Timing::default();
        let mut now = Instant::now();
        let frame = |t: &mut Timing, now, path, changed| {
            t.exchange(path, Duration::ZERO, now, now, Ok(changed))
                .unwrap();
            t.follow(now, Some(now + PICTURE), None);
        };
        frame(&mut t, now, Path::Canvas, true);
        let gaps = [16_681, 25_022, 25_023, 41_703, 41_704, 500_000];
        for us in gaps {
            frame(&mut t, now + Duration::from_millis(5), Path::Canvas, false);
            now += Duration::from_micros(us);
            frame(&mut t, now, Path::Canvas, true);
        }
        t.follow(now, Some(now + Duration::from_millis(100)), None);
        frame(&mut t, now + PICTURE * 6, Path::Canvas, true);
        t.follow(now, None, None);
        frame(&mut t, now + PICTURE * 12, Path::Canvas, true);
        frame(&mut t, now + PICTURE * 13, Path::Motion, true);
        frame(&mut t, now + PICTURE * 14, Path::Canvas, true);
        assert_eq!(t.burst.gaps.count, 6);
        assert_eq!(t.burst.gaps.total, gaps.iter().sum::<u64>() as i64);
        assert_eq!(t.burst.gaps.worst, 500_000);
        assert_eq!(t.burst.gaps.stalls, 1);
        assert_eq!((t.burst.missed_one, t.burst.missed_two), (4, 2));
    }

    #[test]
    fn native_and_web_gpu_animation_gaps_exclude_new_bursts_movies_and_interruptions() {
        let mut t = Timing::default();
        let start = Instant::now();
        let mut flip = |ms, path, pending, native: bool| {
            let now = start + Duration::from_millis(ms);
            t.exchange(path, Duration::ZERO, now, now, Ok(true))
                .unwrap();
            t.follow(now, native.then_some(now), pending);
        };
        // Two native motion frames, then two unrelated Web transitions.
        flip(0, Path::Motion, None, true);
        flip(17, Path::Motion, None, false);
        flip(500, Path::Motion, Some(true), false);
        flip(560, Path::Motion, Some(false), true);
        flip(850, Path::Motion, Some(true), false);
        flip(880, Path::Motion, Some(true), false);
        flip(901, Path::Video, Some(false), false);
        flip(942, Path::Video, Some(false), false);
        flip(995, Path::Motion, Some(true), false);
        flip(1005, Path::Canvas, None, true);
        flip(1010, Path::Motion, None, true);
        let gaps = t.gpu_burst.gaps;
        assert_eq!(
            (gaps.count, gaps.total, gaps.worst, gaps.stalls),
            (3, 107_000, 60_000, 1)
        );
        assert_eq!((t.gpu_burst.missed_one, t.gpu_burst.missed_two), (2, 1));
        assert_eq!(t.burst.gaps.count, 0);
        assert_eq!(t.gpu.cost.count, 10);
    }

    #[test]
    fn owner_counters_saturate_at_the_largest_json_integer() {
        let mut t = Timing::default();
        let now = Instant::now();
        t.cpu.cost.count = i64::MAX;
        t.draw.add(Duration::from_micros(1));
        t.exchange(Path::Canvas, Duration::MAX, now, now, Ok(true))
            .unwrap();
        assert_eq!(t.cpu.cost.count, i64::MAX);
        assert_eq!(t.draw.total, i64::MAX);
        assert_eq!(t.draw.worst, i64::MAX);
    }
}
