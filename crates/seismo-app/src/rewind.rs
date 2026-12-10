//! What the Rewind page shows, worked out from the history: the traces on the drum chart,
//! the gaps where nothing was recorded, the time ruler, and the labels. Pure functions, so
//! they are tested without the UI. Local time comes in as an offset function, because only
//! the app can ask Windows for the time zone.

use seismo_history::time::{DAY, HOUR, MINUTE, Millis, SECOND, floor};
use seismo_history::{Event, Metric, Point, Resolution, Totals};

/// The time spans the chart can show, ending now: label and length.
pub const SPANS: [(&str, Millis); 5] = [
    ("1 h", HOUR),
    ("6 h", 6 * HOUR),
    ("24 h", DAY),
    ("3 d", 3 * DAY),
    ("7 d", 7 * DAY),
];

/// How many of [`SPANS`] fit in the history kept.
pub fn spans_for(retention_hours: u32) -> usize {
    SPANS
        .iter()
        .filter(|(_, len)| *len <= Millis::from(retention_hours.max(24)) * HOUR)
        .count()
}

/// One-second detail for an hour; minute summaries for longer spans.
pub fn resolution(span: Millis) -> Resolution {
    if span <= HOUR {
        Resolution::Seconds
    } else {
        Resolution::Minutes
    }
}

/// Points further apart than this have a gap between them: nothing was recorded.
pub fn gap_for(resolution: Resolution) -> Millis {
    match resolution {
        Resolution::Seconds => 5 * SECOND,
        Resolution::Minutes => 2 * MINUTE,
    }
}

/// The step that the arrow keys move the cursor by: one sample, or with Shift, 1 minute
/// (seconds) or 10 minutes (minutes).
pub fn step_for(resolution: Resolution, big: bool) -> Millis {
    match (resolution, big) {
        (Resolution::Seconds, false) => SECOND,
        (Resolution::Seconds, true) => MINUTE,
        (Resolution::Minutes, false) => MINUTE,
        (Resolution::Minutes, true) => 10 * MINUTE,
    }
}

/// The chart's view box: x from 0 to `WIDTH`, y from 0 (100%) to 100 (0%).
pub const WIDTH: f64 = 1000.0;
/// Points are merged into this many columns, so a long span draws quickly.
const COLUMNS: usize = 500;

/// The value of one total, 0 to 100.
pub fn value(metric: Metric, t: &Totals) -> f32 {
    match metric {
        Metric::Cpu => t.cpu,
        Metric::Memory => t.memory_percent(),
        Metric::Gpu => t.gpu,
    }
}

/// One channel of the chart as SVG path commands: the average as a line, and the peaks as
/// a filled band, so a short spike inside a minute still shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Trace {
    pub line: String,
    pub band: String,
}

fn y(v: f32) -> f64 {
    // Half a unit inside the box at 0 and 100, so the line is not clipped.
    99.0 - f64::from(v.clamp(0.0, 100.0)) * 0.98
}

/// The x position of `t` between `from` (0) and `to` (`WIDTH`).
pub fn x_of(t: Millis, from: Millis, to: Millis) -> f64 {
    if to <= from {
        return 0.0;
    }
    ((t - from) as f64 / (to - from) as f64 * WIDTH).clamp(0.0, WIDTH)
}

/// Splits points where they are more than `gap` apart.
fn segments(points: &[Point], gap: Millis) -> Vec<&[Point]> {
    let mut out = Vec::new();
    let mut start = 0;
    for i in 1..points.len() {
        if points[i].time - points[i - 1].time > gap {
            out.push(&points[start..i]);
            start = i;
        }
    }
    if start < points.len() {
        out.push(&points[start..]);
    }
    out
}

/// Draws one total from `from` to `to`.
pub fn trace(points: &[Point], from: Millis, to: Millis, gap: Millis, metric: Metric) -> Trace {
    let mut line = String::new();
    let mut band = String::new();
    let column_of =
        |t: Millis| ((x_of(t, from, to) / WIDTH * COLUMNS as f64) as usize).min(COLUMNS - 1);
    for seg in segments(points, gap) {
        // Columns of this segment: (column, sum of averages, count, highest peak).
        let mut cols: Vec<(usize, f64, u32, f32)> = Vec::new();
        for p in seg {
            let c = column_of(p.time);
            let avg = f64::from(value(metric, &p.average));
            let peak = value(metric, &p.peak);
            match cols.last_mut() {
                Some(last) if last.0 == c => {
                    last.1 += avg;
                    last.2 += 1;
                    last.3 = last.3.max(peak);
                }
                _ => cols.push((c, avg, 1, peak)),
            }
        }
        let col_w = WIDTH / COLUMNS as f64;
        let xs: Vec<f64> = cols.iter().map(|c| (c.0 as f64 + 0.5) * col_w).collect();
        if cols.len() == 1 {
            // A lone point: a short dash, so it is visible.
            let v = (cols[0].1 / f64::from(cols[0].2)) as f32;
            let (x0, x1) = (xs[0] - col_w / 2.0, xs[0] + col_w / 2.0);
            line.push_str(&format!("M{x0:.1} {:.1} L{x1:.1} {:.1} ", y(v), y(v)));
            continue;
        }
        for (i, c) in cols.iter().enumerate() {
            let v = (c.1 / f64::from(c.2)) as f32;
            let cmd = if i == 0 { 'M' } else { 'L' };
            line.push_str(&format!("{cmd}{:.1} {:.1} ", xs[i], y(v)));
        }
        band.push_str(&format!("M{:.1} 100 ", xs[0]));
        for (i, c) in cols.iter().enumerate() {
            band.push_str(&format!("L{:.1} {:.1} ", xs[i], y(c.3)));
        }
        band.push_str(&format!("L{:.1} 100 Z ", xs[xs.len() - 1]));
    }
    Trace {
        line: line.trim_end().to_string(),
        band: band.trim_end().to_string(),
    }
}

/// Where nothing was recorded, as (start, end) fractions of the width, 0 to 1.
pub fn gaps(points: &[Point], from: Millis, to: Millis, gap: Millis) -> Vec<(f32, f32)> {
    let frac = |t: Millis| (x_of(t, from, to) / WIDTH) as f32;
    let mut out = Vec::new();
    let Some(first) = points.first() else {
        return vec![(0.0, 1.0)];
    };
    if first.time - from > gap {
        out.push((0.0, frac(first.time)));
    }
    for w in points.windows(2) {
        if w[1].time - w[0].time > gap {
            out.push((frac(w[0].time), frac(w[1].time)));
        }
    }
    let last = points[points.len() - 1].time;
    if to - last > gap {
        out.push((frac(last), 1.0));
    }
    out
}

/// A mark on the time ruler.
#[derive(Clone, Debug, PartialEq)]
pub struct RulerMark {
    /// 0 to 1 across the chart.
    pub x: f32,
    /// Empty for a minor mark.
    pub label: String,
}

/// Minor mark step and label step for a span.
fn ruler_steps(span: Millis) -> (Millis, Millis) {
    match span {
        s if s <= HOUR => (5 * MINUTE, 10 * MINUTE),
        s if s <= 6 * HOUR => (15 * MINUTE, HOUR),
        s if s <= DAY => (HOUR, 3 * HOUR),
        s if s <= 3 * DAY => (3 * HOUR, 12 * HOUR),
        _ => (6 * HOUR, DAY),
    }
}

/// The time ruler under the chart, at round local times. `offset(t)` is local time minus
/// UTC at `t`.
pub fn ruler(from: Millis, to: Millis, offset: &dyn Fn(Millis) -> Millis) -> Vec<RulerMark> {
    let (minor, major) = ruler_steps(to - from);
    let mut marks = Vec::new();
    let mut local = floor(from + offset(from), minor);
    // At most a few hundred marks; the bound guards against a broken offset function.
    for _ in 0..1000 {
        let t = local - offset(local - offset(from));
        if t > to {
            break;
        }
        if t >= from {
            let label = if local.rem_euclid(major) == 0 {
                if major >= DAY || (major >= 12 * HOUR && local.rem_euclid(DAY) == 0) {
                    weekday_day(local)
                } else {
                    clock(local, false)
                }
            } else {
                String::new()
            };
            marks.push(RulerMark {
                x: (x_of(t, from, to) / WIDTH) as f32,
                label,
            });
        }
        local += minor;
    }
    marks
}

/// `HH:MM`, or `HH:MM:SS`, of a local time given as milliseconds since 1970 in local time.
pub fn clock(local: Millis, seconds: bool) -> String {
    let in_day = local.rem_euclid(DAY);
    let (h, m, s) = (
        in_day / HOUR,
        in_day % HOUR / MINUTE,
        in_day % MINUTE / SECOND,
    );
    if seconds {
        format!("{h:02}:{m:02}:{s:02}")
    } else {
        format!("{h:02}:{m:02}")
    }
}

const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// "Wed 9" for a local time.
fn weekday_day(local: Millis) -> String {
    let days = local.div_euclid(DAY);
    // 1970-01-01 was a Thursday.
    let weekday = WEEKDAYS[(days + 4).rem_euclid(7) as usize];
    let (_, _, d) = seismo_history::time::civil_date(local);
    format!("{weekday} {d}")
}

/// "Today 09:42:13", "Yesterday 22:47:01", or "Mon 7 Dec 09:42:13", for a local time,
/// compared with the local time `now_local`.
pub fn when(local: Millis, now_local: Millis, seconds: bool) -> String {
    let day = local.div_euclid(DAY);
    let today = now_local.div_euclid(DAY);
    let time = clock(local, seconds);
    match today - day {
        0 => format!("Today {time}"),
        1 => format!("Yesterday {time}"),
        _ => {
            let (_, m, d) = seismo_history::time::civil_date(local);
            let weekday = WEEKDAYS[(day + 4).rem_euclid(7) as usize];
            format!("{weekday} {d} {} {time}", MONTHS[(m - 1) as usize])
        }
    }
}

/// A length of time in words: "45 s", "6 min", "1 h 20 min".
pub fn duration(ms: Millis) -> String {
    let s = (ms.max(0) + SECOND / 2) / SECOND;
    match s {
        0..60 => format!("{s} s"),
        60..3600 => format!("{} min", (s + 30) / 60),
        _ => {
            let minutes = (s + 30) / 60;
            match minutes % 60 {
                0 => format!("{} h", minutes / 60),
                m => format!("{} h {m} min", minutes / 60),
            }
        }
    }
}

/// The short label of an event, for the chart: "CPU 96%".
pub fn event_label(e: &Event) -> String {
    format!("{} {:.0}%", e.metric.label(), e.peak)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(time: Millis, cpu: f32, peak: f32) -> Point {
        Point {
            time,
            seconds: 1,
            average: Totals {
                cpu,
                ..Default::default()
            },
            peak: Totals {
                cpu: peak,
                ..Default::default()
            },
        }
    }

    #[test]
    fn spans_follow_the_retention() {
        assert_eq!(spans_for(24), 3);
        assert_eq!(spans_for(72), 4);
        assert_eq!(spans_for(168), 5);
        assert_eq!(spans_for(1), 3, "24 hours is always offered");
    }

    #[test]
    fn a_gap_breaks_the_line_and_is_reported() {
        let mut points: Vec<Point> = (0..10).map(|s| point(s * SECOND, 50.0, 50.0)).collect();
        points.extend((40..50).map(|s| point(s * SECOND, 50.0, 50.0)));
        let t = trace(&points, 0, 60 * SECOND, 5 * SECOND, Metric::Cpu);
        assert_eq!(t.line.matches('M').count(), 2);
        assert_eq!(t.band.matches('Z').count(), 2);
        let g = gaps(&points, 0, 60 * SECOND, 5 * SECOND);
        assert_eq!(g.len(), 2);
        assert!((g[0].0 - 9.0 / 60.0).abs() < 1e-6);
        assert!((g[0].1 - 40.0 / 60.0).abs() < 1e-6);
        assert!((g[1].0 - 49.0 / 60.0).abs() < 1e-6);
        assert_eq!(g[1].1, 1.0);
    }

    #[test]
    fn no_points_is_one_big_gap() {
        assert_eq!(gaps(&[], 0, HOUR, 5 * SECOND), vec![(0.0, 1.0)]);
        assert_eq!(
            trace(&[], 0, HOUR, 5 * SECOND, Metric::Cpu),
            Trace::default()
        );
    }

    #[test]
    fn many_points_are_merged_into_columns_with_their_peak() {
        // A day of seconds: 86,400 points into 500 columns.
        let points: Vec<Point> = (0..86_400)
            .map(|s| point(s * SECOND, 10.0, if s == 50_000 { 100.0 } else { 10.0 }))
            .collect();
        let t = trace(&points, 0, DAY, 5 * SECOND, Metric::Cpu);
        assert_eq!(t.line.matches('L').count(), COLUMNS - 1);
        // The spike's column reaches the top of the band (y = 1.0); the line does not.
        assert!(t.band.contains(" 1.0 "));
        assert!(!t.line.contains(" 1.0 "));
    }

    #[test]
    fn a_lone_point_is_still_drawn() {
        let t = trace(
            &[point(30 * MINUTE, 50.0, 50.0)],
            0,
            HOUR,
            5 * SECOND,
            Metric::Cpu,
        );
        assert_eq!(t.line.matches('M').count(), 1);
        assert_eq!(t.line.matches('L').count(), 1);
    }

    #[test]
    fn values_stay_inside_the_box() {
        assert_eq!(y(150.0), 1.0);
        assert_eq!(y(-5.0), 99.0);
        assert_eq!(x_of(-10, 0, 100), 0.0);
        assert_eq!(x_of(200, 0, 100), WIDTH);
        assert_eq!(x_of(5, 10, 10), 0.0);
    }

    #[test]
    fn the_ruler_marks_round_local_times() {
        // UTC+5:30, a zone half an hour off the hour.
        let offset = |_: Millis| 5 * HOUR + 30 * MINUTE;
        // From 10:07 UTC (15:37 local) for one hour.
        let from = 10 * HOUR + 7 * MINUTE;
        let marks = ruler(from, from + HOUR, &offset);
        let labels: Vec<&str> = marks
            .iter()
            .filter(|m| !m.label.is_empty())
            .map(|m| m.label.as_str())
            .collect();
        assert_eq!(
            labels,
            vec!["15:40", "15:50", "16:00", "16:10", "16:20", "16:30"]
        );
        assert_eq!(marks.len(), 12);
        assert!(marks.iter().all(|m| (0.0..=1.0).contains(&m.x)));
        assert!(marks.windows(2).all(|w| w[0].x < w[1].x));
    }

    #[test]
    fn long_rulers_name_the_days() {
        let utc = |_: Millis| 0;
        // 2026-12-09 is a Wednesday.
        let wed = seismo_history::time::from_civil(2026, 12, 9);
        let marks = ruler(wed - 2 * HOUR, wed + 6 * DAY, &utc);
        let labels: Vec<&str> = marks
            .iter()
            .filter(|m| !m.label.is_empty())
            .map(|m| m.label.as_str())
            .collect();
        assert_eq!(labels[0], "Wed 9");
        assert_eq!(labels[1], "Thu 10");
        let three = ruler(wed - 2 * HOUR, wed + 3 * DAY - 2 * HOUR, &utc);
        let labels: Vec<&str> = three
            .iter()
            .filter(|m| !m.label.is_empty())
            .map(|m| m.label.as_str())
            .collect();
        assert_eq!(&labels[..3], &["Wed 9", "12:00", "Thu 10"]);
    }

    #[test]
    fn words_for_times_and_lengths() {
        let wed = seismo_history::time::from_civil(2026, 12, 9);
        let t = wed + 9 * HOUR + 42 * MINUTE + 13 * SECOND;
        assert_eq!(when(t, t + HOUR, true), "Today 09:42:13");
        assert_eq!(when(t, t + DAY, false), "Yesterday 09:42");
        assert_eq!(when(t, t + 3 * DAY, true), "Wed 9 Dec 09:42:13");
        assert_eq!(duration(44_600), "45 s");
        assert_eq!(duration(6 * MINUTE + 12 * SECOND), "6 min");
        assert_eq!(duration(HOUR + 20 * MINUTE), "1 h 20 min");
        assert_eq!(duration(2 * HOUR), "2 h");
        assert_eq!(duration(-5), "0 s");
    }

    #[test]
    fn steps_and_resolutions() {
        assert_eq!(resolution(HOUR), Resolution::Seconds);
        assert_eq!(resolution(6 * HOUR), Resolution::Minutes);
        assert_eq!(step_for(Resolution::Seconds, true), MINUTE);
        assert_eq!(step_for(Resolution::Minutes, false), MINUTE);
    }

    #[test]
    fn event_labels() {
        let e = Event {
            metric: Metric::Memory,
            start: 0,
            end: 1,
            peak: 93.6,
            app_id: String::new(),
            app_title: String::new(),
        };
        assert_eq!(event_label(&e), "Memory 94%");
    }
}
