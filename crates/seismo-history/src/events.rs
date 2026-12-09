//! Finds spikes while recording: a total at 90% or more for 30 seconds starts an event,
//! and it ends once the total stays below 80% for 10 seconds.

use std::collections::HashMap;

use crate::codec::{Event, Metric};
use crate::tick::Tick;
use crate::time::{Millis, SECOND};

/// An event starts at or above this value...
pub const HIGH: f32 = 90.0;
/// ...held for this long.
pub const START_AFTER: Millis = 30 * SECOND;
/// It ends when the value stays below this...
pub const LOW: f32 = 80.0;
/// ...for this long.
pub const END_AFTER: Millis = 10 * SECOND;
/// Samples further apart than this mean recording stopped (sleep, Seismo closed): any
/// event ends at the last sample before the gap.
pub const GAP: Millis = 5 * SECOND;

/// A spike being watched: above `HIGH` since `start`, and an event once `confirmed`.
struct Run {
    start: Millis,
    confirmed: bool,
    peak: f32,
    last: Millis,
    /// Since when the value has been below `LOW`, while the event lasts.
    low_since: Option<Millis>,
    /// How much of the resource each app used during the run: (title, sum).
    usage: HashMap<String, (String, f64)>,
}

impl Run {
    fn event(&self, metric: Metric, end: Millis) -> Event {
        let top = self
            .usage
            .iter()
            .filter(|(_, (_, sum))| *sum > 0.0)
            // Highest use first; the ID breaks ties, so the result does not depend on the
            // hash map's order.
            .max_by(|a, b| a.1.1.total_cmp(&b.1.1).then_with(|| b.0.cmp(a.0)));
        Event {
            metric,
            start: self.start,
            end,
            peak: self.peak,
            app_id: top.map(|(id, _)| id.clone()).unwrap_or_default(),
            app_title: top.map(|(_, (title, _))| title.clone()).unwrap_or_default(),
        }
    }

    fn add(&mut self, metric: Metric, tick: &Tick, value: f32) {
        self.peak = self.peak.max(value);
        self.last = tick.time;
        for a in &tick.apps {
            let used = match metric {
                Metric::Cpu => f64::from(a.cpu),
                Metric::Memory => a.memory as f64,
                Metric::Gpu => f64::from(a.gpu),
            };
            let e = self
                .usage
                .entry(a.info.id.clone())
                .or_insert_with(|| (a.info.title.clone(), 0.0));
            e.0.clone_from(&a.info.title);
            e.1 += used;
        }
    }
}

struct Watch {
    metric: Metric,
    run: Option<Run>,
}

impl Watch {
    fn push(&mut self, tick: &Tick, value: f32) -> Option<Event> {
        let value = if value.is_nan() { 0.0 } else { value };
        let Some(run) = &mut self.run else {
            if value >= HIGH {
                let mut run = Run {
                    start: tick.time,
                    confirmed: false,
                    peak: value,
                    last: tick.time,
                    low_since: None,
                    usage: HashMap::new(),
                };
                run.add(self.metric, tick, value);
                self.run = Some(run);
            }
            return None;
        };
        if !run.confirmed {
            if value < HIGH {
                self.run = None;
                return None;
            }
            run.add(self.metric, tick, value);
            if tick.time - run.start >= START_AFTER {
                run.confirmed = true;
            }
            return None;
        }
        run.add(self.metric, tick, value);
        if value >= LOW {
            run.low_since = None;
            return None;
        }
        let since = *run.low_since.get_or_insert(tick.time);
        if tick.time - since >= END_AFTER {
            let event = run.event(self.metric, since);
            self.run = None;
            return Some(event);
        }
        None
    }

    /// Ends the run: an event if it was confirmed, at the moment it dropped below `LOW` or
    /// else at its last sample.
    fn finish(&mut self) -> Option<Event> {
        let run = self.run.take()?;
        run.confirmed
            .then(|| run.event(self.metric, run.low_since.unwrap_or(run.last)))
    }

    fn ongoing(&self) -> Option<Event> {
        let run = self.run.as_ref()?;
        run.confirmed.then(|| run.event(self.metric, run.last))
    }
}

/// Watches the CPU, memory and GPU totals.
pub struct Detector {
    watches: [Watch; 3],
    last: Option<Millis>,
}

impl Default for Detector {
    fn default() -> Self {
        Self {
            watches: Metric::ALL.map(|metric| Watch { metric, run: None }),
            last: None,
        }
    }
}

impl Detector {
    /// Adds a sample and returns the events that ended with it.
    pub fn push(&mut self, tick: &Tick) -> Vec<Event> {
        let mut ended = Vec::new();
        if let Some(last) = self.last
            && (tick.time - last > GAP || tick.time < last)
        {
            ended = self.finish();
        }
        self.last = Some(tick.time);
        let t = &tick.totals;
        let values = [t.cpu, t.memory_percent(), t.gpu];
        for (watch, value) in self.watches.iter_mut().zip(values) {
            ended.extend(watch.push(tick, value));
        }
        ended
    }

    /// Ends every event now, for example when Seismo quits.
    pub fn finish(&mut self) -> Vec<Event> {
        self.last = None;
        self.watches.iter_mut().filter_map(Watch::finish).collect()
    }

    /// Events that have started and not ended yet, each ending at its latest sample.
    pub fn ongoing(&self) -> Vec<Event> {
        self.watches.iter().filter_map(Watch::ongoing).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::{AppInfo, Totals};
    use crate::tick::AppSample;

    fn tick(second: i64, cpu: f32, memory_percent: u64, apps: &[(&str, f32)]) -> Tick {
        Tick {
            time: second * SECOND,
            totals: Totals {
                cpu,
                memory_used: memory_percent,
                memory_total: 100,
                gpu: 0.0,
            },
            apps: apps
                .iter()
                .map(|(id, cpu)| AppSample {
                    info: AppInfo {
                        id: (*id).into(),
                        title: format!("{id} title"),
                        image: String::new(),
                        path: None,
                    },
                    cpu: *cpu,
                    memory: 1,
                    gpu: 0.0,
                    processes: 1,
                })
                .collect(),
        }
    }

    /// Feeds one CPU value per second from second `from`, and collects the events.
    fn feed(d: &mut Detector, from: i64, values: &[f32]) -> Vec<Event> {
        let mut out = Vec::new();
        for (i, &v) in values.iter().enumerate() {
            let busy = if v >= 50.0 { v - 1.0 } else { 0.0 };
            out.extend(d.push(&tick(
                from + i as i64,
                v,
                10,
                &[("app:rustc", busy), ("app:other", 1.0)],
            )));
        }
        out
    }

    #[test]
    fn a_spike_of_30_seconds_becomes_an_event() {
        let mut d = Detector::default();
        let mut values = vec![10.0; 5];
        values.extend(vec![95.0; 40]); // seconds 5 to 44
        values.extend(vec![50.0; 12]); // from second 45
        let events = feed(&mut d, 0, &values);
        assert_eq!(events.len(), 1);
        let e = &events[0];
        assert_eq!(e.metric, Metric::Cpu);
        assert_eq!(e.start, 5 * SECOND);
        // It ended when the value dropped, not when the 10 seconds were over.
        assert_eq!(e.end, 45 * SECOND);
        assert_eq!(e.peak, 95.0);
        assert_eq!(e.app_id, "app:rustc");
        assert_eq!(e.app_title, "app:rustc title");
    }

    #[test]
    fn a_short_spike_is_not_an_event() {
        let mut d = Detector::default();
        let mut values = vec![99.0; 30]; // 29 seconds from first to last sample
        values.extend(vec![10.0; 20]);
        assert!(feed(&mut d, 0, &values).is_empty());
        assert!(d.finish().is_empty());
    }

    #[test]
    fn a_dip_between_80_and_90_does_not_end_an_event() {
        let mut d = Detector::default();
        let mut values = vec![95.0; 35];
        values.extend(vec![85.0; 20]);
        values.extend(vec![95.0; 5]);
        values.extend(vec![10.0; 11]);
        let events = feed(&mut d, 0, &values);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].end, 60 * SECOND);
    }

    #[test]
    fn a_short_drop_below_80_does_not_end_an_event() {
        let mut d = Detector::default();
        let mut values = vec![95.0; 35];
        values.extend(vec![10.0; 5]);
        values.extend(vec![95.0; 5]);
        values.extend(vec![10.0; 11]);
        let events = feed(&mut d, 0, &values);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].end, 45 * SECOND);
    }

    #[test]
    fn a_gap_in_recording_ends_the_event_at_the_last_sample() {
        let mut d = Detector::default();
        assert!(feed(&mut d, 0, &[95.0; 40]).is_empty());
        assert_eq!(d.ongoing().len(), 1);
        // The PC slept; the next sample is 10 minutes later.
        let events = feed(&mut d, 640, &[10.0]);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].end, 39 * SECOND);
        assert!(d.ongoing().is_empty());
    }

    #[test]
    fn finishing_reports_only_confirmed_events() {
        let mut d = Detector::default();
        feed(&mut d, 0, &[95.0; 40]);
        let events = d.finish();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].end, 39 * SECOND);
        assert!(d.finish().is_empty());
    }

    #[test]
    fn memory_events_use_the_share_of_memory_in_use() {
        let mut d = Detector::default();
        let mut events = Vec::new();
        for s in 0..45 {
            events.extend(d.push(&tick(s, 5.0, 93, &[])));
        }
        for s in 45..60 {
            events.extend(d.push(&tick(s, 5.0, 50, &[])));
        }
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].metric, Metric::Memory);
        // No app data: the event still has a time and a peak, just no app.
        assert_eq!(events[0].app_id, "");
        assert_eq!(events[0].peak, 93.0);
    }

    #[test]
    fn nan_values_are_treated_as_zero() {
        let mut d = Detector::default();
        assert!(feed(&mut d, 0, &[f32::NAN; 60]).is_empty());
        assert!(d.finish().is_empty());
    }
}
