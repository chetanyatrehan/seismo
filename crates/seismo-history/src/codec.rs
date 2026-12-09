//! The records in a history file and their bytes. See `docs/decisions/0002-history-store.md`
//! for the layout.
//!
//! Decoding never panics: every read is bounds-checked, and damaged bytes give `None`.

use crate::crc::crc32;
use crate::time::Millis;

/// The first 8 bytes of every history file.
pub const MAGIC: [u8; 8] = *b"SEISMOH\0";
/// The format version this code writes and reads.
pub const VERSION: u16 = 1;
/// Length of the file header.
pub const HEADER_LEN: usize = 16;
/// Length of the length and checksum in front of each record.
pub const FRAME_LEN: usize = 8;
/// Records longer than this are treated as damage.
pub const MAX_RECORD: usize = 1 << 20;
/// Longest string stored, in bytes. Longer ones are cut at a character boundary.
pub const MAX_TEXT: usize = 1024;

const KIND_APP: u8 = 1;
const KIND_SAMPLE: u8 = 2;
const KIND_EVENT: u8 = 3;

/// Totals for the whole PC.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Totals {
    /// CPU use of all logical CPUs, 0 to 100.
    pub cpu: f32,
    /// Memory in use, in bytes (stored in KiB).
    pub memory_used: u64,
    /// Installed memory Windows can use, in bytes (stored in KiB).
    pub memory_total: u64,
    /// Use of the busiest GPU engine, 0 to 100.
    pub gpu: f32,
}

impl Totals {
    /// Memory in use as a percentage of the total, 0 to 100.
    pub fn memory_percent(&self) -> f32 {
        if self.memory_total == 0 {
            0.0
        } else {
            (self.memory_used as f64 / self.memory_total as f64 * 100.0) as f32
        }
    }
}

/// The names of an app, written once per file and referred to by number.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AppInfo {
    /// The live view's row ID, for example `app:chrome.exe`.
    pub id: String,
    /// The name shown, for example `Google Chrome`.
    pub title: String,
    /// The exe name, for example `chrome.exe`.
    pub image: String,
    /// The exe path, when Seismo could read it. Used for the icon.
    pub path: Option<String>,
}

/// What one app used, in a sample on disk. `app` is the number of its [`AppInfo`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AppUse {
    pub app: u32,
    /// CPU use, 0 to 100, as a share of all logical CPUs.
    pub cpu: f32,
    /// Private memory in bytes (stored in KiB).
    pub memory: u64,
    /// GPU use, 0 to 100.
    pub gpu: f32,
    /// How many processes the app had.
    pub processes: u16,
}

/// One sample on disk: a second, or a summary of a minute.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sample {
    /// When it was taken; for a minute, the start of the minute.
    pub time: Millis,
    /// How many one-second samples it covers: 1 for a second.
    pub seconds: u16,
    /// Averages over the samples it covers.
    pub average: Totals,
    /// The highest values over the samples it covers.
    pub peak: Totals,
    pub apps: Vec<AppUse>,
}

/// Which total an event is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Metric {
    Cpu,
    Memory,
    Gpu,
}

impl Metric {
    pub const ALL: [Metric; 3] = [Metric::Cpu, Metric::Memory, Metric::Gpu];

    pub fn label(self) -> &'static str {
        match self {
            Metric::Cpu => "CPU",
            Metric::Memory => "Memory",
            Metric::Gpu => "GPU",
        }
    }

    fn code(self) -> u8 {
        match self {
            Metric::Cpu => 0,
            Metric::Memory => 1,
            Metric::Gpu => 2,
        }
    }

    fn from_code(code: u8) -> Option<Self> {
        Some(match code {
            0 => Metric::Cpu,
            1 => Metric::Memory,
            2 => Metric::Gpu,
            _ => return None,
        })
    }
}

/// A spike found while recording.
#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub metric: Metric,
    pub start: Millis,
    pub end: Millis,
    /// The highest value during the event, 0 to 100.
    pub peak: f32,
    /// The app that used the most of the resource during the event, if any.
    pub app_id: String,
    pub app_title: String,
}

/// A record read from a file.
#[derive(Clone, Debug, PartialEq)]
pub enum Record {
    /// Names for app number `.0`. A later record for the same number replaces it.
    App(u32, AppInfo),
    Sample(Sample),
    Event(Event),
    /// A kind this version does not know; written by a newer Seismo.
    Unknown,
}

/// A file header for a level whose samples are `step_secs` seconds apart.
pub fn header(step_secs: u32) -> [u8; HEADER_LEN] {
    let mut h = [0u8; HEADER_LEN];
    h[0..8].copy_from_slice(&MAGIC);
    h[8..10].copy_from_slice(&VERSION.to_le_bytes());
    h[12..16].copy_from_slice(&step_secs.to_le_bytes());
    h
}

/// What a file header says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeaderCheck {
    /// A header this version can read, with the step in seconds.
    Ok(u32),
    /// A Seismo history file from a newer format version.
    NewerVersion(u16),
    /// Not a Seismo history file, or a header cut short.
    Damaged,
}

pub fn check_header(bytes: &[u8]) -> HeaderCheck {
    let Some(h) = bytes.get(..HEADER_LEN) else {
        return HeaderCheck::Damaged;
    };
    if h[0..8] != MAGIC {
        return HeaderCheck::Damaged;
    }
    let version = u16::from_le_bytes([h[8], h[9]]);
    if version > VERSION {
        return HeaderCheck::NewerVersion(version);
    }
    if version == 0 {
        return HeaderCheck::Damaged;
    }
    HeaderCheck::Ok(u32::from_le_bytes([h[12], h[13], h[14], h[15]]))
}

/// Builds the bytes of a record body.
#[derive(Default)]
struct Out(Vec<u8>);

impl Out {
    fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    fn u16(&mut self, v: u16) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn i64(&mut self, v: i64) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn percent(&mut self, v: f32) {
        self.u16(percent_code(v));
    }
    fn kib(&mut self, bytes: u64) {
        self.u32(u32::try_from(bytes.div_ceil(1024)).unwrap_or(u32::MAX));
    }
    fn text(&mut self, s: &str) {
        let s = cut(s, MAX_TEXT);
        self.u16(s.len() as u16);
        self.0.extend_from_slice(s.as_bytes());
    }
    fn totals(&mut self, t: &Totals) {
        self.percent(t.cpu);
        self.kib(t.memory_used);
        self.kib(t.memory_total);
        self.percent(t.gpu);
    }
}

/// Reads a record body.
struct In<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> In<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.at.checked_add(n)?;
        let s = self.bytes.get(self.at..end)?;
        self.at = end;
        Some(s)
    }
    fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }
    fn u16(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.take(2)?.try_into().ok()?))
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn i64(&mut self) -> Option<i64> {
        Some(i64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }
    fn percent(&mut self) -> Option<f32> {
        Some(f32::from(self.u16()?.min(10_000)) / 100.0)
    }
    fn kib(&mut self) -> Option<u64> {
        Some(u64::from(self.u32()?) * 1024)
    }
    fn text(&mut self) -> Option<String> {
        let n = usize::from(self.u16()?);
        String::from_utf8(self.take(n)?.to_vec()).ok()
    }
    fn totals(&mut self) -> Option<Totals> {
        Some(Totals {
            cpu: self.percent()?,
            memory_used: self.kib()?,
            memory_total: self.kib()?,
            gpu: self.percent()?,
        })
    }
    fn done(&self) -> bool {
        self.at == self.bytes.len()
    }
}

/// A percentage in hundredths, 0 to 10000. Values outside 0 to 100 are clamped, and NaN
/// is stored as 0.
fn percent_code(v: f32) -> u16 {
    if v.is_nan() {
        0
    } else {
        (v.clamp(0.0, 100.0) * 100.0).round() as u16
    }
}

/// `s` cut to at most `max` bytes, at a character boundary.
fn cut(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// Frames a body: length, checksum, kind, body.
fn frame(kind: u8, body: &[u8]) -> Vec<u8> {
    let len = u32::try_from(body.len() + 1).unwrap_or(u32::MAX);
    let mut out = Vec::with_capacity(FRAME_LEN + 1 + body.len());
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&crc32(&[&[kind], body]).to_le_bytes());
    out.push(kind);
    out.extend_from_slice(body);
    out
}

pub fn encode_app(index: u32, info: &AppInfo) -> Vec<u8> {
    let mut o = Out::default();
    o.u32(index);
    o.text(&info.id);
    o.text(&info.title);
    o.text(&info.image);
    o.text(info.path.as_deref().unwrap_or(""));
    frame(KIND_APP, &o.0)
}

pub fn encode_sample(s: &Sample) -> Vec<u8> {
    let mut o = Out::default();
    o.i64(s.time);
    o.u16(s.seconds);
    o.totals(&s.average);
    o.totals(&s.peak);
    let apps = &s.apps[..s.apps.len().min(usize::from(u16::MAX))];
    o.u16(apps.len() as u16);
    for a in apps {
        o.u32(a.app);
        o.percent(a.cpu);
        o.kib(a.memory);
        o.percent(a.gpu);
        o.u16(a.processes);
    }
    frame(KIND_SAMPLE, &o.0)
}

pub fn encode_event(e: &Event) -> Vec<u8> {
    let mut o = Out::default();
    o.u8(e.metric.code());
    o.i64(e.start);
    o.i64(e.end);
    o.percent(e.peak);
    o.text(&e.app_id);
    o.text(&e.app_title);
    frame(KIND_EVENT, &o.0)
}

fn decode_body(kind: u8, body: &[u8]) -> Option<Record> {
    let mut i = In { bytes: body, at: 0 };
    let record = match kind {
        KIND_APP => {
            let index = i.u32()?;
            let id = i.text()?;
            let title = i.text()?;
            let image = i.text()?;
            let path = i.text()?;
            Record::App(
                index,
                AppInfo {
                    id,
                    title,
                    image,
                    path: (!path.is_empty()).then_some(path),
                },
            )
        }
        KIND_SAMPLE => {
            let time = i.i64()?;
            let seconds = i.u16()?;
            let average = i.totals()?;
            let peak = i.totals()?;
            let n = usize::from(i.u16()?);
            let mut apps = Vec::with_capacity(n.min(256));
            for _ in 0..n {
                apps.push(AppUse {
                    app: i.u32()?,
                    cpu: i.percent()?,
                    memory: i.kib()?,
                    gpu: i.percent()?,
                    processes: i.u16()?,
                });
            }
            Record::Sample(Sample {
                time,
                seconds,
                average,
                peak,
                apps,
            })
        }
        KIND_EVENT => Record::Event(Event {
            metric: Metric::from_code(i.u8()?)?,
            start: i.i64()?,
            end: i.i64()?,
            peak: i.percent()?,
            app_id: i.text()?,
            app_title: i.text()?,
        }),
        _ => return Some(Record::Unknown),
    };
    // A known kind must use its whole body; extra bytes mean damage.
    i.done().then_some(record)
}

/// What [`decode_at`] found.
#[derive(Debug, PartialEq)]
pub enum Decoded {
    /// A good record and the offset just after it.
    Record(Record, usize),
    /// The bytes end exactly here.
    End,
    /// A record cut short or damaged. Nothing after it can be trusted.
    Damaged,
}

/// Decodes the record that starts at `at`.
pub fn decode_at(bytes: &[u8], at: usize) -> Decoded {
    if at == bytes.len() {
        return Decoded::End;
    }
    let Some(frame) = at.checked_add(FRAME_LEN).and_then(|end| bytes.get(at..end)) else {
        return Decoded::Damaged;
    };
    let len = u32::from_le_bytes([frame[0], frame[1], frame[2], frame[3]]) as usize;
    let crc = u32::from_le_bytes([frame[4], frame[5], frame[6], frame[7]]);
    if len == 0 || len > MAX_RECORD {
        return Decoded::Damaged;
    }
    let start = at + FRAME_LEN;
    let Some(data) = bytes.get(start..start + len) else {
        return Decoded::Damaged;
    };
    if crc32(&[data]) != crc {
        return Decoded::Damaged;
    }
    match decode_body(data[0], &data[1..]) {
        Some(record) => Decoded::Record(record, start + len),
        None => Decoded::Damaged,
    }
}

/// Reads the length of the record whose 8-byte frame is `frame`, for reading one record
/// from a file: returns how many bytes follow the frame, or `None` if it is damaged.
pub fn body_len(frame: &[u8; FRAME_LEN]) -> Option<usize> {
    let len = u32::from_le_bytes([frame[0], frame[1], frame[2], frame[3]]) as usize;
    (len > 0 && len <= MAX_RECORD).then_some(len)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn totals(cpu: f32, used_mib: u64, gpu: f32) -> Totals {
        Totals {
            cpu,
            memory_used: used_mib * 1_048_576,
            memory_total: 16 * 1_073_741_824,
            gpu,
        }
    }

    fn sample() -> Sample {
        Sample {
            time: 1_796_812_200_000,
            seconds: 1,
            average: totals(12.34, 8000, 5.5),
            peak: totals(99.99, 9000, 100.0),
            apps: vec![
                AppUse {
                    app: 0,
                    cpu: 7.25,
                    memory: 512 * 1024,
                    gpu: 0.0,
                    processes: 21,
                },
                AppUse {
                    app: 7,
                    cpu: 0.01,
                    memory: 3 * 1024,
                    gpu: 42.5,
                    processes: 1,
                },
            ],
        }
    }

    fn decode_one(bytes: &[u8]) -> Record {
        match decode_at(bytes, 0) {
            Decoded::Record(r, next) => {
                assert_eq!(next, bytes.len());
                r
            }
            other => panic!("expected a record, got {other:?}"),
        }
    }

    #[test]
    fn samples_round_trip() {
        let s = sample();
        assert_eq!(decode_one(&encode_sample(&s)), Record::Sample(s));
    }

    #[test]
    fn apps_round_trip_with_and_without_a_path() {
        let with = AppInfo {
            id: "app:chrome.exe".into(),
            title: "Google Chrome".into(),
            image: "chrome.exe".into(),
            path: Some(r"C:\Program Files\Google\Chrome\Application\chrome.exe".into()),
        };
        let without = AppInfo {
            path: None,
            ..with.clone()
        };
        assert_eq!(decode_one(&encode_app(3, &with)), Record::App(3, with));
        assert_eq!(
            decode_one(&encode_app(4, &without)),
            Record::App(4, without)
        );
    }

    #[test]
    fn events_round_trip() {
        let e = Event {
            metric: Metric::Gpu,
            start: 10,
            end: 70_000,
            peak: 97.5,
            app_id: "app:game.exe".into(),
            app_title: "Some Game · ünïcode".into(),
        };
        assert_eq!(decode_one(&encode_event(&e)), Record::Event(e));
    }

    #[test]
    fn values_are_clamped_and_rounded() {
        let mut s = sample();
        s.average.cpu = 150.0;
        s.average.gpu = f32::NAN;
        s.peak.cpu = -3.0;
        s.apps[0].memory = 1; // rounds up to 1 KiB
        let Record::Sample(back) = decode_one(&encode_sample(&s)) else {
            panic!()
        };
        assert_eq!(back.average.cpu, 100.0);
        assert_eq!(back.average.gpu, 0.0);
        assert_eq!(back.peak.cpu, 0.0);
        assert_eq!(back.apps[0].memory, 1024);
    }

    #[test]
    fn long_text_is_cut_at_a_character_boundary() {
        let long = "é".repeat(MAX_TEXT); // 2 bytes each
        let info = AppInfo {
            id: long.clone(),
            ..Default::default()
        };
        let Record::App(_, back) = decode_one(&encode_app(0, &info)) else {
            panic!()
        };
        assert_eq!(back.id.len(), MAX_TEXT);
        assert!(long.starts_with(&back.id));
    }

    #[test]
    fn every_cut_and_every_flipped_byte_is_noticed() {
        let bytes = encode_sample(&sample());
        for len in 0..bytes.len() {
            let d = decode_at(&bytes[..len], 0);
            assert!(
                matches!(d, Decoded::Damaged | Decoded::End),
                "cut at {len}: {d:?}"
            );
        }
        for i in 0..bytes.len() {
            let mut b = bytes.clone();
            b[i] ^= 0x5A;
            assert_eq!(decode_at(&b, 0), Decoded::Damaged, "byte {i}");
        }
    }

    #[test]
    fn unknown_kinds_are_skipped_not_damage() {
        let bytes = frame(200, b"future data");
        assert_eq!(decode_one(&bytes), Record::Unknown);
    }

    #[test]
    fn random_bytes_never_panic() {
        // A small LCG, so the test needs no dependency and is the same every run.
        let mut seed = 0x1234_5678_9abc_def0u64;
        let mut next = || {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) as u8
        };
        let good = encode_sample(&sample());
        for round in 0..5_000 {
            let len = usize::from(next()) % 96;
            let mut bytes: Vec<u8> = (0..len).map(|_| next()).collect();
            if round % 2 == 0 {
                // Half the time, start from a real frame so the body decoder is reached.
                let mut b = good.clone();
                b.truncate(FRAME_LEN + 1);
                b.extend_from_slice(&bytes);
                bytes = b;
            }
            let _ = decode_at(&bytes, 0);
        }
    }

    #[test]
    fn headers() {
        let h = header(60);
        assert_eq!(check_header(&h), HeaderCheck::Ok(60));
        assert_eq!(check_header(&h[..10]), HeaderCheck::Damaged);
        let mut newer = h;
        newer[8] = 9;
        assert_eq!(check_header(&newer), HeaderCheck::NewerVersion(9));
        let mut other = h;
        other[0] = b'X';
        assert_eq!(check_header(&other), HeaderCheck::Damaged);
    }

    #[test]
    fn memory_percent() {
        let t = Totals {
            memory_used: 4,
            memory_total: 16,
            ..Default::default()
        };
        assert_eq!(t.memory_percent(), 25.0);
        assert_eq!(Totals::default().memory_percent(), 0.0);
    }
}
