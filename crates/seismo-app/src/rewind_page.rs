//! The Rewind page: fills the drum chart, the moment under the cursor and the events list
//! from the history, and moves the cursor.

use std::collections::HashMap;
use std::rc::Rc;

use seismo_core::format;
use seismo_history::time::{HOUR, MINUTE, Millis, SECOND, floor, from_civil};
use seismo_history::{Event, Metric, Moment, Resolution, Store};
use slint::{ModelRc, VecModel};

use crate::rewind::{self, SPANS};
use crate::ui::{ChannelData, EventRow, GapData, MainWindow, MarkData, MomentRow, PickData};
use crate::view::{FULL_CPU, FULL_GPU, FULL_MEMORY_SHARE, heat};

/// Where the cursor is and what is shown.
pub struct RewindView {
    /// An index into [`SPANS`].
    span: usize,
    /// Until the user picks a span, the shortest one that shows all of the history, so a
    /// new history is not a thin line at the edge of a 24-hour chart.
    span_auto: bool,
    /// `None` follows the latest sample ("live").
    cursor: Option<Millis>,
    /// The chosen event, by start and metric, so it stays chosen as new events arrive.
    selected: Option<(Millis, Metric)>,
    channels: Rc<VecModel<ChannelData>>,
    gaps: Rc<VecModel<GapData>>,
    marks: Rc<VecModel<MarkData>>,
    picks: Rc<VecModel<PickData>>,
    moment: Rc<VecModel<MomentRow>>,
    events: Rc<VecModel<EventRow>>,
    /// The events as listed, for clicks on the list.
    listed: Vec<Event>,
}

impl RewindView {
    pub fn new() -> Self {
        Self {
            // 24 hours.
            span: 2,
            span_auto: true,
            cursor: None,
            selected: None,
            channels: Rc::new(VecModel::default()),
            gaps: Rc::new(VecModel::default()),
            marks: Rc::new(VecModel::default()),
            picks: Rc::new(VecModel::default()),
            moment: Rc::new(VecModel::default()),
            events: Rc::new(VecModel::default()),
            listed: Vec::new(),
        }
    }

    pub fn bind(&self, ui: &MainWindow) {
        ui.set_rewind_channels(ModelRc::from(self.channels.clone()));
        ui.set_rewind_gaps(ModelRc::from(self.gaps.clone()));
        ui.set_rewind_marks(ModelRc::from(self.marks.clone()));
        ui.set_rewind_picks(ModelRc::from(self.picks.clone()));
        ui.set_rewind_moment(ModelRc::from(self.moment.clone()));
        ui.set_rewind_events(ModelRc::from(self.events.clone()));
    }

    fn span_len(&self) -> Millis {
        SPANS[self.span].1
    }

    fn resolution(&self) -> Resolution {
        rewind::resolution(self.span_len())
    }

    /// Fills the page. `icons` looks up an app icon by exe path.
    pub fn render(
        &mut self,
        ui: &MainWindow,
        store: Option<&Store>,
        recording: bool,
        retention_hours: u32,
        icons: &mut dyn FnMut(&str) -> Option<slint::Image>,
    ) {
        let spans = rewind::spans_for(retention_hours);
        let now = seismo_history::time::now();
        if self.span_auto
            && let Some(earliest) = store.and_then(Store::earliest)
        {
            let age = now - earliest;
            self.span = SPANS[..spans]
                .iter()
                .position(|(_, len)| *len >= age)
                .unwrap_or(2);
        }
        if self.span >= spans {
            self.span = spans - 1;
        }
        let span = self.span_len();
        let (from, to) = (now - span, now);
        let resolution = self.resolution();
        if let Some(c) = self.cursor
            && c < from
        {
            self.cursor = Some(from);
        }
        let cursor = self.cursor.unwrap_or(now);

        let names: Vec<slint::SharedString> = SPANS[..spans]
            .iter()
            .map(|(label, _)| (*label).into())
            .collect();
        ui.set_rewind_spans(ModelRc::from(Rc::new(VecModel::from(names))));
        ui.set_rewind_span(self.span as i32);
        ui.set_rewind_live(self.cursor.is_none());

        let points = store
            .map(|s| s.points(from, to, resolution))
            .unwrap_or_default();
        let gap = rewind::gap_for(resolution);
        let moment = store.and_then(|s| s.moment(cursor, resolution));

        // The chart.
        let channel = |metric: Metric, label: &str, kind: i32| {
            let t = rewind::trace(&points, from, to, gap, metric);
            let value = moment.as_ref().map_or_else(
                || "–".to_string(),
                |m| format!("{:.0}%", rewind::value(metric, &m.average)),
            );
            ChannelData {
                label: label.into(),
                metric: kind,
                line: t.line.into(),
                band: t.band.into(),
                value: value.into(),
            }
        };
        self.channels.set_vec(vec![
            channel(Metric::Cpu, "CPU", 0),
            channel(Metric::Memory, "MEMORY", 1),
            channel(Metric::Gpu, "GPU", 2),
        ]);
        self.gaps.set_vec(
            rewind::gaps(&points, from, to, gap)
                .into_iter()
                .map(|(x0, x1)| GapData { x0, x1 })
                .collect::<Vec<_>>(),
        );
        self.marks.set_vec(
            rewind::ruler(from, to, &local_offset)
                .into_iter()
                .map(|m| MarkData {
                    x: m.x,
                    label: m.label.into(),
                })
                .collect::<Vec<_>>(),
        );
        ui.set_rewind_cursor(if self.cursor.is_some() {
            (rewind::x_of(cursor, from, to) / rewind::WIDTH) as f32
        } else {
            1.0
        });

        // Events: picks on the chart and the list.
        let events = store.map(Store::events).unwrap_or_default();
        self.picks.set_vec(picks(&events, from, to, self.selected));
        let now_local = now + local_offset(now);
        self.events.set_vec(
            events
                .iter()
                .map(|e| EventRow {
                    when: rewind::when(e.start + local_offset(e.start), now_local, false).into(),
                    title: rewind::event_label(e).into(),
                    detail: if e.app_title.is_empty() {
                        "".into()
                    } else {
                        format!("· {}", e.app_title).into()
                    },
                    duration: rewind::duration(e.end - e.start).into(),
                    selected: self.selected == Some((e.start, e.metric)),
                })
                .collect::<Vec<_>>(),
        );
        let kept = match retention_hours {
            h if h <= 24 => "last 24 h".to_string(),
            h => format!("last {} days", h / 24),
        };
        ui.set_rewind_events_note(format!("{kept} · {}", events.len()).into());
        self.listed = events;

        // The moment under the cursor.
        let seconds = resolution == Resolution::Seconds;
        let shown = moment.as_ref().map_or(cursor, |m| m.time);
        let at = rewind::when(shown + local_offset(shown), now_local, seconds);
        ui.set_rewind_at(
            if self.cursor.is_none() {
                format!("Live · {at}")
            } else {
                at
            }
            .into(),
        );
        let sort_by = self.selected.map_or(Metric::Cpu, |(_, m)| m);
        match &moment {
            Some(m) => {
                ui.set_rewind_resolution(
                    if m.seconds <= 1 {
                        "1-second sample".to_string()
                    } else {
                        format!("1-minute summary of {} samples", m.seconds)
                    }
                    .into(),
                );
                ui.set_rewind_summary(summary(m).into());
                ui.set_rewind_empty("".into());
                self.moment.set_vec(moment_rows(m, sort_by, icons));
            }
            None => {
                ui.set_rewind_resolution("".into());
                ui.set_rewind_summary("".into());
                let empty = if !recording {
                    "Recording is off. Turn on \"Record history\" in Settings to use Rewind."
                } else if store.is_none() {
                    "The history could not be opened. Settings shows why."
                } else if store.and_then(Store::earliest).is_none() {
                    "Nothing recorded yet. Seismo records every second while it runs, also from the notification area when the window is closed."
                } else {
                    "Nothing was recorded at this time: Seismo was not running, or the PC was asleep."
                };
                ui.set_rewind_empty(empty.into());
                self.moment.set_vec(Vec::new());
            }
        }
    }

    /// A click or drag on the chart, `x` from 0 to 1. The right edge is live.
    pub fn scrub(&mut self, x: f32) {
        self.selected = None;
        if x >= 0.995 {
            self.cursor = None;
            return;
        }
        let now = seismo_history::time::now();
        let span = self.span_len();
        self.cursor = Some(now - span + (f64::from(x) * span as f64) as Millis);
    }

    /// The arrow keys: one sample, or more with Shift. Stepping past now goes live.
    pub fn step(&mut self, direction: i32, big: bool) {
        let now = seismo_history::time::now();
        let step = rewind::step_for(self.resolution(), big);
        let base = self.cursor.unwrap_or(match self.resolution() {
            // Live with minutes shows the minute so far; one step back is the minute before.
            Resolution::Minutes => floor(now, MINUTE),
            Resolution::Seconds => now,
        });
        let next = base + Millis::from(direction) * step;
        self.selected = None;
        self.cursor = if next >= now {
            None
        } else {
            Some(next.max(now - self.span_len()))
        };
    }

    /// `[` and `]`: the previous or next event from the cursor.
    pub fn jump(&mut self, direction: i32) {
        let cursor = self.cursor.unwrap_or_else(seismo_history::time::now);
        let current = self
            .selected
            .and_then(|s| self.listed.iter().position(|e| (e.start, e.metric) == s));
        let target = match (current, direction < 0) {
            (Some(i), true) => i.checked_sub(1),
            (Some(i), false) => (i + 1 < self.listed.len()).then_some(i + 1),
            (None, true) => self.listed.iter().rposition(|e| e.start < cursor),
            (None, false) => self.listed.iter().position(|e| e.start > cursor),
        };
        if let Some(i) = target {
            self.pick(i);
        }
    }

    /// Shows event `i` of the list: the cursor goes to its start, and the span widens if
    /// the event is older than the span shows.
    pub fn pick(&mut self, i: usize) {
        let Some(e) = self.listed.get(i) else { return };
        let (start, metric) = (e.start, e.metric);
        self.show_event(start, metric);
    }

    /// Shows the event that started at `start`, for example from "Why is my PC slow?".
    pub fn show_event(&mut self, start: Millis, metric: Metric) {
        let now = seismo_history::time::now();
        let age = now - start;
        if age > self.span_len()
            && let Some(fit) = SPANS.iter().position(|(_, len)| *len > age + 10 * MINUTE)
        {
            self.span = self.span.max(fit);
            self.span_auto = false;
        }
        self.selected = Some((start, metric));
        self.cursor = Some(start + SECOND);
    }

    pub fn go_live(&mut self) {
        self.cursor = None;
        self.selected = None;
    }

    pub fn choose_span(&mut self, i: usize) {
        if i < SPANS.len() {
            self.span = i;
            self.span_auto = false;
        }
    }
}

/// Local time minus UTC at `t`, from the Windows time zone rules for that date.
pub fn local_offset(t: Millis) -> Millis {
    let Some(l) = seismo_collect::system::local_time(t) else {
        return 0;
    };
    let local = from_civil(i64::from(l.year), u32::from(l.month), u32::from(l.day))
        + i64::from(l.hour) * HOUR
        + i64::from(l.minute) * MINUTE
        + i64::from(l.second) * SECOND;
    // Offsets are whole minutes; the local time has no milliseconds.
    (local - floor(t, SECOND)).div_euclid(MINUTE) * MINUTE
}

/// Picks for the events that start inside the chart. Labels go on two rows so neighbours
/// do not overlap, and to the left of their line near the right edge.
fn picks(
    events: &[Event],
    from: Millis,
    to: Millis,
    selected: Option<(Millis, Metric)>,
) -> Vec<PickData> {
    // A label is about 90 px wide on a chart about 900 px wide.
    const LABEL: f32 = 0.11;
    let mut row_end = [f32::MIN; 2];
    let mut out = Vec::new();
    for e in events.iter().filter(|e| e.start >= from && e.start <= to) {
        let x = (rewind::x_of(e.start, from, to) / rewind::WIDTH) as f32;
        let flip = x > 0.86;
        let start = if flip { x - LABEL } else { x };
        let row = if start > row_end[0] { 0 } else { 1 };
        row_end[row] = start + LABEL;
        out.push(PickData {
            x,
            label: rewind::event_label(e).into(),
            selected: selected == Some((e.start, e.metric)),
            row: row as i32,
            flip,
        });
    }
    out
}

/// One line about the totals at a moment.
fn summary(m: &Moment) -> String {
    let gb = |b: u64| format!("{:.1}", b as f64 / 1_073_741_824.0);
    let mut s = format!(
        "CPU {:.0}% · Memory {} of {} GB · GPU {:.0}%",
        m.average.cpu,
        gb(m.average.memory_used),
        gb(m.average.memory_total),
        m.average.gpu
    );
    // A minute summary also says how high the CPU and GPU went within the minute.
    if m.seconds > 1 && (m.peak.cpu - m.average.cpu >= 1.0 || m.peak.gpu - m.average.gpu >= 1.0) {
        s.push_str(&format!(
            " · highest CPU {:.0}%, GPU {:.0}%",
            m.peak.cpu, m.peak.gpu
        ));
    }
    s
}

fn moment_rows(
    m: &Moment,
    sort_by: Metric,
    icons: &mut dyn FnMut(&str) -> Option<slint::Image>,
) -> Vec<MomentRow> {
    let mut apps = m.apps.clone();
    match sort_by {
        Metric::Cpu => apps.sort_by(|a, b| b.cpu.total_cmp(&a.cpu)),
        Metric::Memory => apps.sort_by_key(|a| std::cmp::Reverse(a.memory)),
        Metric::Gpu => apps.sort_by(|a, b| b.gpu.total_cmp(&a.gpu)),
    }
    let mem_full = m.average.memory_total as f64 * FULL_MEMORY_SHARE;
    // Apps with the same name get their exe name as a subtitle, as in the live view.
    let mut titles: HashMap<String, usize> = HashMap::new();
    for a in &apps {
        *titles.entry(a.info.title.to_lowercase()).or_default() += 1;
    }
    apps.iter()
        .map(|a| {
            let icon = a.info.path.as_deref().and_then(&mut *icons);
            let title = if a.processes > 1 {
                format!("{} ({})", a.info.title, a.processes)
            } else {
                a.info.title.clone()
            };
            let subtitle = if titles[&a.info.title.to_lowercase()] > 1 {
                a.info.image.clone()
            } else {
                String::new()
            };
            MomentRow {
                title: title.into(),
                subtitle: subtitle.into(),
                cpu: format::percent(f64::from(a.cpu)).into(),
                cpu_heat: heat(f64::from(a.cpu), FULL_CPU),
                memory: format::memory(a.memory).into(),
                mem_heat: heat(a.memory as f64, mem_full),
                gpu: format::percent(f64::from(a.gpu)).into(),
                gpu_heat: heat(f64::from(a.gpu), FULL_GPU),
                has_icon: icon.is_some(),
                icon: icon.unwrap_or_default(),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(start: Millis, peak: f32) -> Event {
        Event {
            metric: Metric::Cpu,
            start,
            end: start + MINUTE,
            peak,
            app_id: String::new(),
            app_title: String::new(),
        }
    }

    #[test]
    fn close_picks_take_turns_between_two_rows() {
        let events = [
            event(100, 95.0),
            event(105, 96.0),
            event(500, 97.0),
            event(990, 99.0),
        ];
        let p = picks(&events, 0, 1000, Some((500, Metric::Cpu)));
        assert_eq!(p.len(), 4);
        assert_eq!((p[0].row, p[1].row), (0, 1));
        assert_eq!(p[2].row, 0);
        assert!(p[2].selected && !p[0].selected);
        assert!(p[3].flip, "near the right edge the label turns left");
    }

    #[test]
    fn picks_outside_the_chart_are_left_out() {
        let events = [event(-10, 95.0), event(2000, 95.0)];
        assert!(picks(&events, 0, 1000, None).is_empty());
    }

    #[test]
    fn local_offset_is_whole_minutes_and_within_14_hours() {
        let t = 1_796_812_215_123;
        let off = local_offset(t);
        assert_eq!(off % MINUTE, 0);
        assert!(off.abs() <= 14 * HOUR);
    }

    #[test]
    fn stepping_forward_past_now_goes_live() {
        let mut v = RewindView::new();
        v.choose_span(0);
        v.step(-1, false);
        assert!(v.cursor.is_some());
        v.step(1, true);
        assert!(v.cursor.is_none());
        v.scrub(0.5);
        let c = v.cursor.unwrap();
        assert!((seismo_history::time::now() - c - 30 * MINUTE).abs() < 5 * SECOND);
        v.scrub(1.0);
        assert!(v.cursor.is_none());
    }
}
