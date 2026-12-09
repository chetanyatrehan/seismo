//! The history folder: recording, levels of detail, retention, and reading back.

use std::collections::{HashMap, VecDeque};
use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

use crate::codec::{AppInfo, Event, Record, Totals};
use crate::events::Detector;
use crate::segment::{self, AppEntry, Writer};
use crate::summary::{MinuteBuilder, Summary};
use crate::tick::{AppSample, Tick};
use crate::time::{DAY, HOUR, MINUTE, Millis, SECOND, day_stamp, floor, hour_stamp, parse_stamp};

/// How long the one-second files are kept. Rewind shows one-second detail for the last
/// hour; one more hour is kept so the hour before the current file is always complete.
pub const SECONDS_KEPT: Millis = 2 * HOUR;
const SECONDS_PREFIX: &str = "s-";
const MINUTES_PREFIX: &str = "m-";
const EXTENSION: &str = ".seis";
const LOCK_FILE: &str = "history.lock";

/// How much history to keep.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    /// Minute summaries and events older than this are deleted.
    pub retention_hours: u32,
    /// The most the history folder may take on disk. The oldest days are deleted first.
    pub cap_bytes: u64,
    /// Files are only deleted once this many minutes have been recorded since the store
    /// was opened. A PC can start with a wrong clock (a flat CMOS battery, a restored
    /// virtual machine) and Windows corrects it a little later; without this wait, a clock
    /// that is days ahead would make the whole history look old enough to delete.
    pub settle_minutes: u32,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            retention_hours: 24,
            cap_bytes: 64 * 1024 * 1024,
            settle_minutes: 10,
        }
    }
}

impl Options {
    fn retention(&self) -> Millis {
        Millis::from(self.retention_hours.max(1)) * HOUR
    }
}

/// The detail of a timeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resolution {
    Seconds,
    Minutes,
}

/// A point on the timeline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub time: Millis,
    /// How many one-second samples it covers.
    pub seconds: u16,
    pub average: Totals,
    pub peak: Totals,
}

/// Everything recorded at one moment: the totals and the busiest apps.
#[derive(Clone, Debug, PartialEq)]
pub struct Moment {
    pub time: Millis,
    /// 1 for a one-second sample; up to 60 for a minute summary.
    pub seconds: u16,
    pub average: Totals,
    pub peak: Totals,
    pub apps: Vec<AppSample>,
}

/// Why the history could not be opened.
#[derive(Debug)]
pub enum OpenError {
    /// Another Seismo is recording into this folder.
    Locked,
    Io(io::Error),
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OpenError::Locked => write!(f, "another Seismo is recording the history"),
            OpenError::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for OpenError {}

impl From<io::Error> for OpenError {
    fn from(e: io::Error) -> Self {
        OpenError::Io(e)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Level {
    Seconds,
    Minutes,
}

impl Level {
    fn prefix(self) -> &'static str {
        match self {
            Level::Seconds => SECONDS_PREFIX,
            Level::Minutes => MINUTES_PREFIX,
        }
    }
    fn step_secs(self) -> u32 {
        match self {
            Level::Seconds => 1,
            Level::Minutes => 60,
        }
    }
    /// How long one file covers.
    fn span(self) -> Millis {
        match self {
            Level::Seconds => HOUR,
            Level::Minutes => DAY,
        }
    }
    fn file_name(self, t: Millis) -> String {
        let stamp = match self {
            Level::Seconds => hour_stamp(t),
            Level::Minutes => day_stamp(t),
        };
        format!("{}{stamp}{EXTENSION}", self.prefix())
    }
    /// The level and start time of a history file name.
    fn parse(name: &str) -> Option<(Level, Millis)> {
        let stem = name.strip_suffix(EXTENSION)?;
        let (level, stamp) = if let Some(s) = stem.strip_prefix(SECONDS_PREFIX) {
            (Level::Seconds, s)
        } else {
            (Level::Minutes, stem.strip_prefix(MINUTES_PREFIX)?)
        };
        let expected = if level == Level::Seconds { 10 } else { 8 };
        (stamp.len() == expected).then_some(())?;
        Some((level, parse_stamp(stamp)?))
    }
}

struct FileInfo {
    name: String,
    level: Level,
    start: Millis,
    /// App names, for files that are not being written. The file being written keeps its
    /// own in its [`Writer`].
    apps: HashMap<u32, AppInfo>,
    size: u64,
}

#[derive(Clone, Copy)]
struct Entry {
    point: Point,
    file: u32,
    offset: u64,
}

/// The history of one user, in one folder. Only one `Store` can be open on a folder at a
/// time; it holds a lock file open until it is dropped.
pub struct Store {
    dir: PathBuf,
    options: Options,
    _lock: File,
    files: HashMap<u32, FileInfo>,
    next_file: u32,
    seconds: Vec<Entry>,
    minutes: Vec<Entry>,
    events: Vec<Event>,
    second_writer: Option<(u32, Writer)>,
    minute_writer: Option<(u32, Writer)>,
    builder: MinuteBuilder,
    detector: Detector,
    last_time: Option<Millis>,
    /// Summaries and events not written yet because a write failed; tried again with the
    /// next sample.
    pending: VecDeque<Pending>,
    /// Minutes summarised since the store was opened; see [`Options::settle_minutes`].
    minutes_recorded: u32,
}

enum Pending {
    Summary(Summary),
    /// An event, and when it was found (it goes into that day's minutes file).
    Event(Event, Millis),
}

impl Store {
    /// Opens (or creates) the history in `dir`. `now` is the current time. Reads every
    /// file once and rebuilds minute summaries that a crash left out. Nothing is deleted
    /// here: old files go once Seismo has recorded for a few minutes (see
    /// [`Options::settle_minutes`]), so a wrong clock at start-up cannot delete anything.
    pub fn open(dir: &Path, options: Options, now: Millis) -> Result<Store, OpenError> {
        std::fs::create_dir_all(dir)?;
        let lock = lock(&dir.join(LOCK_FILE))?;
        let mut store = Store {
            dir: dir.to_path_buf(),
            options,
            _lock: lock,
            files: HashMap::new(),
            next_file: 0,
            seconds: Vec::new(),
            minutes: Vec::new(),
            events: Vec::new(),
            second_writer: None,
            minute_writer: None,
            builder: MinuteBuilder::default(),
            detector: Detector::default(),
            last_time: None,
            pending: VecDeque::new(),
            minutes_recorded: 0,
        };

        let mut found: Vec<(Level, Millis, String)> = std::fs::read_dir(dir)?
            .filter_map(|e| e.ok())
            .filter_map(|e| {
                let name = e.file_name().into_string().ok()?;
                let (level, start) = Level::parse(&name)?;
                Some((level, start, name))
            })
            .collect();
        found.sort_by(|a, b| (a.1, &a.2).cmp(&(b.1, &b.2)));

        // Minutes first: they say up to when the summaries are complete.
        for (level, start, name) in found.iter().filter(|f| f.0 == Level::Minutes) {
            store.load(*level, *start, name, &mut |_, _| {});
        }
        let summarised_until = store
            .minutes
            .iter()
            .map(|e| e.point.time + MINUTE)
            .max()
            .unwrap_or(Millis::MIN);

        // Then seconds, collecting those no minute summary covers yet.
        let mut orphans: Vec<Tick> = Vec::new();
        for (level, start, name) in found.iter().filter(|f| f.0 == Level::Seconds) {
            store.load(*level, *start, name, &mut |sample, apps| {
                if sample.time >= summarised_until {
                    orphans.push(to_tick(sample, apps));
                }
            });
        }
        sort_entries(&mut store.minutes);
        sort_entries(&mut store.seconds);
        store.events.sort_by_key(|e| e.start);

        // Summaries a crash or a forced shutdown left out. The minute that is still going
        // on continues in the builder.
        orphans.sort_by_key(|t| t.time);
        let current_minute = floor(now, MINUTE);
        let mut rebuild = MinuteBuilder::default();
        for tick in &orphans {
            if floor(tick.time, MINUTE) >= current_minute {
                // Normally one minute; more only if the clock went back across the restart.
                if let Some(summary) = store.builder.push(tick) {
                    store.write_summary(&summary)?;
                }
                store.last_time = Some(tick.time);
            } else if let Some(summary) = rebuild.push(tick) {
                store.write_summary(&summary)?;
            }
        }
        if let Some(summary) = rebuild.finish() {
            store.write_summary(&summary)?;
        }

        store.prune(now, false);
        Ok(store)
    }

    /// Reads one file into the index. `each_sample` sees every sample with the file's app
    /// names. A damaged file, or one from a newer Seismo, adds nothing to the index but is
    /// still listed, so retention deletes it once it is old.
    fn load(
        &mut self,
        level: Level,
        start: Millis,
        name: &str,
        each_sample: &mut dyn FnMut(&crate::codec::Sample, &HashMap<u32, AppInfo>),
    ) {
        let path = self.dir.join(name);
        let scan = match segment::scan_file(&path) {
            Ok(Ok(scan)) => scan,
            Ok(Err(_)) => segment::Scan {
                good_len: std::fs::metadata(&path).map_or(0, |m| m.len()),
                ..Default::default()
            },
            // Could not be read at all (in use by another program): leave it alone.
            Err(_) => return,
        };
        let id = self.next_file;
        self.next_file += 1;
        for (offset, record) in &scan.records {
            match record {
                Record::Sample(s) => {
                    each_sample(s, &scan.apps);
                    let entry = Entry {
                        point: point_of(s),
                        file: id,
                        offset: *offset,
                    };
                    match level {
                        Level::Seconds => self.seconds.push(entry),
                        Level::Minutes => self.minutes.push(entry),
                    }
                }
                Record::Event(e) => self.events.push(e.clone()),
                Record::App(..) | Record::Unknown => {}
            }
        }
        self.files.insert(
            id,
            FileInfo {
                name: name.to_string(),
                level,
                start,
                apps: scan.apps,
                size: scan.good_len,
            },
        );
    }

    /// Records one sample. Samples must come in time order, about one per second; one at
    /// the same time as (or just before) the last is ignored. A failed write is returned,
    /// and the next call tries again.
    pub fn record(&mut self, tick: &Tick) -> io::Result<()> {
        if let Some(last) = self.last_time {
            let dt = tick.time - last;
            // A repeat, or the clock stepping back a little. A big step back (the clock was
            // corrected) is recorded: the timeline is sorted by time when read.
            if dt <= 0 && dt > -2 * MINUTE {
                return Ok(());
            }
        }

        let file = self.writer_for(Level::Seconds, tick.time)?;
        let entries: Vec<AppEntry<'_>> = tick
            .apps
            .iter()
            .map(|a| AppEntry {
                info: &a.info,
                cpu: a.cpu,
                memory: a.memory,
                gpu: a.gpu,
                processes: a.processes,
            })
            .collect();
        let written = match &mut self.second_writer {
            Some((_, w)) => w.write_sample(tick.time, 1, tick.totals, tick.totals, &entries),
            None => return Ok(()),
        };
        let offset = match written {
            Ok(offset) => offset,
            Err(e) => {
                // The file may now end in half a record; reopening cuts it off.
                self.release_writer(Level::Seconds);
                return Err(e);
            }
        };
        insert_sorted(
            &mut self.seconds,
            Entry {
                point: Point {
                    time: tick.time,
                    seconds: 1,
                    average: tick.totals,
                    peak: tick.totals,
                },
                file,
                offset,
            },
        );
        self.last_time = Some(tick.time);

        let mut minute_ended = false;
        if let Some(summary) = self.builder.push(tick) {
            minute_ended = true;
            self.minutes_recorded = self.minutes_recorded.saturating_add(1);
            self.pending.push_back(Pending::Summary(summary));
        }
        for event in self.detector.push(tick) {
            self.pending.push_back(Pending::Event(event, tick.time));
        }
        self.flush_pending()?;
        if minute_ended {
            let settled = self.minutes_recorded >= self.options.settle_minutes;
            self.prune(tick.time, settled);
        }
        Ok(())
    }

    /// Writes the summaries and events still waiting, oldest first. Stops at the first
    /// failure, keeping it and the rest for the next try.
    fn flush_pending(&mut self) -> io::Result<()> {
        while let Some(next) = self.pending.pop_front() {
            let result = match &next {
                Pending::Summary(summary) => self.write_summary(summary),
                Pending::Event(event, at) => self.write_event(event, *at),
            };
            if let Err(e) = result {
                self.pending.push_front(next);
                return Err(e);
            }
        }
        Ok(())
    }

    /// Writes events still going on as ended now. Call before quitting; dropping the store
    /// does it too. Minute summaries are not written early: the next start rebuilds the
    /// last minute from the one-second file, so a crash loses nothing either.
    pub fn close(&mut self) -> io::Result<()> {
        let now = self.last_time.unwrap_or_else(crate::time::now);
        for event in self.detector.finish() {
            self.pending.push_back(Pending::Event(event, now));
        }
        self.flush_pending()
    }

    /// Changes how much is kept, and deletes what is now too old. The user asked for this,
    /// so it does not wait for [`Options::settle_minutes`].
    pub fn set_options(&mut self, options: Options, now: Millis) {
        self.options = options;
        self.prune(now, true);
    }

    pub fn options(&self) -> Options {
        self.options
    }

    /// The timeline from `from` to `to`, oldest first. Minutes include the minute that is
    /// still being recorded.
    pub fn points(&self, from: Millis, to: Millis, resolution: Resolution) -> Vec<Point> {
        let entries = match resolution {
            Resolution::Seconds => &self.seconds,
            Resolution::Minutes => &self.minutes,
        };
        let from = match resolution {
            Resolution::Seconds => from,
            Resolution::Minutes => floor(from, MINUTE),
        };
        let a = entries.partition_point(|e| e.point.time < from);
        let b = entries.partition_point(|e| e.point.time <= to);
        let mut points: Vec<Point> = entries[a..b.max(a)].iter().map(|e| e.point).collect();
        if resolution == Resolution::Minutes
            && let Some(current) = self.builder.current()
            && current.time >= from
            && current.time <= to
            && points.last().is_none_or(|p| p.time < current.time)
        {
            points.push(point_of_summary(&current));
        }
        points
    }

    /// What was recorded at `at`: the one-second sample within a second of it, or else the
    /// minute it falls in. `None` when nothing was recorded then.
    pub fn moment(&self, at: Millis, resolution: Resolution) -> Option<Moment> {
        let seconds_first = resolution == Resolution::Seconds;
        let first = if seconds_first {
            self.second_at(at)
        } else {
            self.minute_at(at)
        };
        first.or_else(|| {
            if seconds_first {
                self.minute_at(at)
            } else {
                self.second_at(at)
            }
        })
    }

    fn second_at(&self, at: Millis) -> Option<Moment> {
        let i = self.seconds.partition_point(|e| e.point.time < at);
        let candidates = [i.checked_sub(1), Some(i)];
        let best = candidates
            .into_iter()
            .flatten()
            .filter_map(|i| self.seconds.get(i))
            .min_by_key(|e| (e.point.time - at).abs())?;
        if (best.point.time - at).abs() > 3 * SECOND / 2 {
            return None;
        }
        self.read_moment(best)
    }

    fn minute_at(&self, at: Millis) -> Option<Moment> {
        if let Some(current) = self.builder.current()
            && at >= current.time
            && at < current.time + MINUTE
        {
            return Some(Moment {
                time: current.time,
                seconds: current.seconds,
                average: current.average,
                peak: current.peak,
                apps: current.apps,
            });
        }
        let i = self.minutes.partition_point(|e| e.point.time <= at);
        let e = self.minutes.get(i.checked_sub(1)?)?;
        if at >= e.point.time + MINUTE {
            return None;
        }
        self.read_moment(e)
    }

    fn read_moment(&self, e: &Entry) -> Option<Moment> {
        let info = self.files.get(&e.file)?;
        let Ok(Some(Record::Sample(s))) =
            segment::read_record(&self.dir.join(&info.name), e.offset)
        else {
            return None;
        };
        let apps = self.apps_of(e.file);
        Some(Moment {
            time: s.time,
            seconds: s.seconds,
            average: s.average,
            peak: s.peak,
            apps: s
                .apps
                .iter()
                .filter_map(|u| {
                    Some(AppSample {
                        info: apps.get(&u.app)?.clone(),
                        cpu: u.cpu,
                        memory: u.memory,
                        gpu: u.gpu,
                        processes: u.processes,
                    })
                })
                .collect(),
        })
    }

    /// The app names of a file, from its writer while it is being written.
    fn apps_of(&self, file: u32) -> &HashMap<u32, AppInfo> {
        for (id, w) in [&self.second_writer, &self.minute_writer]
            .into_iter()
            .flatten()
        {
            if *id == file {
                return w.apps();
            }
        }
        &self.files[&file].apps
    }

    /// Events of the kept period, oldest first, including ones still going on.
    pub fn events(&self) -> Vec<Event> {
        let mut all = self.events.clone();
        all.extend(self.detector.ongoing());
        all.sort_by_key(|e| e.start);
        all
    }

    /// The earliest time anything is kept for.
    pub fn earliest(&self) -> Option<Millis> {
        let m = self.minutes.first().map(|e| e.point.time);
        let s = self.seconds.first().map(|e| e.point.time);
        m.into_iter().chain(s).min()
    }

    /// The earliest time one-second detail is kept for.
    pub fn earliest_second(&self) -> Option<Millis> {
        self.seconds.first().map(|e| e.point.time)
    }

    /// The bytes the history files take on disk.
    pub fn disk_bytes(&self) -> u64 {
        self.files
            .iter()
            .map(|(id, f)| self.size_of(*id).unwrap_or(f.size))
            .sum()
    }

    fn size_of(&self, file: u32) -> Option<u64> {
        [&self.second_writer, &self.minute_writer]
            .into_iter()
            .flatten()
            .find(|(id, _)| *id == file)
            .map(|(_, w)| w.file_len())
    }

    /// Deletes all history. Recording goes on from the next sample.
    pub fn clear(&mut self) -> io::Result<()> {
        self.second_writer = None;
        self.minute_writer = None;
        let mut failed = None;
        for f in self.files.values() {
            if let Err(e) = std::fs::remove_file(self.dir.join(&f.name))
                && e.kind() != io::ErrorKind::NotFound
            {
                failed = Some(e);
            }
        }
        self.files.clear();
        self.seconds.clear();
        self.minutes.clear();
        self.events.clear();
        self.builder = MinuteBuilder::default();
        self.detector = Detector::default();
        self.last_time = None;
        failed.map_or(Ok(()), Err)
    }

    /// The file `t` belongs to on `level`, with its writer open. Returns the file's ID.
    fn writer_for(&mut self, level: Level, t: Millis) -> io::Result<u32> {
        let name = level.file_name(t);
        let slot = match level {
            Level::Seconds => &self.second_writer,
            Level::Minutes => &self.minute_writer,
        };
        if let Some((id, _)) = slot
            && self.files.get(id).is_some_and(|f| f.name == name)
        {
            return Ok(*id);
        }
        self.release_writer(level);
        let (writer, _) = Writer::open(&self.dir.join(&name), level.step_secs())?;
        let id = match self.files.iter().find(|(_, f)| f.name == name) {
            Some((id, _)) => *id,
            None => {
                let id = self.next_file;
                self.next_file += 1;
                self.files.insert(
                    id,
                    FileInfo {
                        name,
                        level,
                        start: floor(t, level.span()),
                        apps: HashMap::new(),
                        size: writer.file_len(),
                    },
                );
                id
            }
        };
        match level {
            Level::Seconds => self.second_writer = Some((id, writer)),
            Level::Minutes => self.minute_writer = Some((id, writer)),
        }
        Ok(id)
    }

    /// Closes the writer of `level`. Its names and size go back to the file's entry, so
    /// the file can still be read.
    fn release_writer(&mut self, level: Level) {
        let old = match level {
            Level::Seconds => self.second_writer.take(),
            Level::Minutes => self.minute_writer.take(),
        };
        if let Some((id, w)) = old
            && let Some(f) = self.files.get_mut(&id)
        {
            f.apps = w.apps().clone();
            f.size = w.file_len();
        }
    }

    /// Writes a minute summary, unless that minute already has one (possible when the
    /// clock went back).
    fn write_summary(&mut self, s: &Summary) -> io::Result<()> {
        if self
            .minutes
            .binary_search_by_key(&s.time, |e| e.point.time)
            .is_ok()
        {
            return Ok(());
        }
        let file = self.writer_for(Level::Minutes, s.time)?;
        let entries: Vec<AppEntry<'_>> = s
            .apps
            .iter()
            .map(|a| AppEntry {
                info: &a.info,
                cpu: a.cpu,
                memory: a.memory,
                gpu: a.gpu,
                processes: a.processes,
            })
            .collect();
        let written = match &mut self.minute_writer {
            Some((_, w)) => w.write_sample(s.time, s.seconds, s.average, s.peak, &entries),
            None => return Ok(()),
        };
        let offset = match written {
            Ok(offset) => offset,
            Err(e) => {
                self.release_writer(Level::Minutes);
                return Err(e);
            }
        };
        insert_sorted(
            &mut self.minutes,
            Entry {
                point: point_of_summary(s),
                file,
                offset,
            },
        );
        Ok(())
    }

    /// Stores an event in the minutes file of the day it is written.
    fn write_event(&mut self, event: &Event, now: Millis) -> io::Result<()> {
        self.writer_for(Level::Minutes, now)?;
        if let Some((_, w)) = &mut self.minute_writer
            && let Err(e) = w.write_event(event)
        {
            self.release_writer(Level::Minutes);
            return Err(e);
        }
        self.events.push(event.clone());
        Ok(())
    }

    /// Forgets entries that are no longer kept and, with `delete`, deletes their files:
    /// one-second files older than [`SECONDS_KEPT`], minute files older than the
    /// retention, and the oldest days if the folder is over its size cap. Files being
    /// written are never deleted, and neither are files dated in the future: the clock may
    /// be the thing that is wrong, and they go once their time has passed.
    fn prune(&mut self, now: Millis, delete: bool) {
        let retention = self.options.retention();
        let active: Vec<u32> = [&self.second_writer, &self.minute_writer]
            .into_iter()
            .flatten()
            .map(|(id, _)| *id)
            .collect();
        let mut doomed: Vec<u32> = self
            .files
            .iter()
            .filter(|(id, f)| {
                let keep_for = match f.level {
                    Level::Seconds => SECONDS_KEPT,
                    Level::Minutes => retention,
                };
                let too_old = f.start + f.level.span() <= now - keep_for;
                delete && !active.contains(id) && too_old
            })
            .map(|(id, _)| *id)
            .collect();

        // The size cap: oldest minute files first, then oldest second files.
        let mut total: u64 = self
            .files
            .iter()
            .filter(|(id, _)| !doomed.contains(id))
            .map(|(id, f)| self.size_of(*id).unwrap_or(f.size))
            .sum();
        if delete && total > self.options.cap_bytes {
            let mut candidates: Vec<(u32, Level, Millis, u64)> = self
                .files
                .iter()
                .filter(|(id, _)| !doomed.contains(id) && !active.contains(id))
                .map(|(id, f)| (*id, f.level, f.start, f.size))
                .collect();
            candidates.sort_by_key(|c| (c.1 == Level::Seconds, c.2));
            for (id, _, _, size) in candidates {
                if total <= self.options.cap_bytes {
                    break;
                }
                doomed.push(id);
                total = total.saturating_sub(size);
            }
        }

        for id in doomed {
            let Some(f) = self.files.get(&id) else {
                continue;
            };
            match std::fs::remove_file(self.dir.join(&f.name)) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                // In use by another program (an antivirus scan, a backup): try next time.
                Err(_) => continue,
            }
            self.files.remove(&id);
            self.seconds.retain(|e| e.file != id);
            self.minutes.retain(|e| e.file != id);
        }

        let cutoff = now - retention;
        self.minutes.retain(|e| e.point.time + MINUTE > cutoff);
        self.seconds.retain(|e| e.point.time > now - SECONDS_KEPT);
        self.events.retain(|e| e.end > cutoff);
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        let _ = self.close();
    }
}

/// Opens the lock file without sharing, so a second store on the same folder fails.
fn lock(path: &Path) -> Result<File, OpenError> {
    use std::os::windows::fs::OpenOptionsExt;
    const ERROR_SHARING_VIOLATION: i32 = 32;
    const ERROR_LOCK_VIOLATION: i32 = 33;
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .open(path)
        .map_err(|e| match e.raw_os_error() {
            Some(ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION) => OpenError::Locked,
            _ => OpenError::Io(e),
        })
}

fn point_of(s: &crate::codec::Sample) -> Point {
    Point {
        time: s.time,
        seconds: s.seconds,
        average: s.average,
        peak: s.peak,
    }
}

fn point_of_summary(s: &Summary) -> Point {
    Point {
        time: s.time,
        seconds: s.seconds,
        average: s.average,
        peak: s.peak,
    }
}

fn to_tick(s: &crate::codec::Sample, apps: &HashMap<u32, AppInfo>) -> Tick {
    Tick {
        time: s.time,
        totals: s.average,
        apps: s
            .apps
            .iter()
            .filter_map(|u| {
                Some(AppSample {
                    info: apps.get(&u.app)?.clone(),
                    cpu: u.cpu,
                    memory: u.memory,
                    gpu: u.gpu,
                    processes: u.processes,
                })
            })
            .collect(),
    }
}

/// Sorts by time, keeping the file order for equal times.
fn sort_entries(entries: &mut [Entry]) {
    entries.sort_by_key(|e| e.point.time);
}

fn insert_sorted(entries: &mut Vec<Entry>, entry: Entry) {
    if entries
        .last()
        .is_none_or(|last| last.point.time <= entry.point.time)
    {
        entries.push(entry);
    } else {
        let i = entries.partition_point(|e| e.point.time <= entry.point.time);
        entries.insert(i, entry);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::Metric;
    use crate::testdir::TestDir;

    /// 2026-12-09 10:00:00 UTC.
    const T0: Millis = 1_796_810_400_000;

    /// Options that delete old files right away, for the retention tests.
    fn eager() -> Options {
        Options {
            settle_minutes: 0,
            ..Options::default()
        }
    }

    fn app(id: &str, cpu: f32) -> AppSample {
        AppSample {
            info: AppInfo {
                id: id.into(),
                title: format!("{id} title"),
                image: format!("{id}.exe"),
                path: None,
            },
            cpu,
            memory: 1024 * 1024,
            gpu: 0.0,
            processes: 2,
        }
    }

    fn tick(time: Millis, cpu: f32) -> Tick {
        Tick {
            time,
            totals: Totals {
                cpu,
                memory_used: 4 * 1024 * 1024 * 1024,
                memory_total: 16 * 1024 * 1024 * 1024,
                gpu: 1.0,
            },
            apps: vec![app("app:a", cpu / 2.0), app("app:b", 1.0)],
        }
    }

    /// Records one sample per second from `from` for `seconds` seconds.
    fn run(store: &mut Store, from: Millis, seconds: i64, cpu: f32) {
        for s in 0..seconds {
            store.record(&tick(from + s * SECOND, cpu)).unwrap();
        }
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        v.sort();
        v
    }

    #[test]
    fn records_seconds_and_minutes_and_reads_them_back() {
        let dir = TestDir::new("store-basic");
        let mut store = Store::open(dir.path(), Options::default(), T0).unwrap();
        run(&mut store, T0, 150, 20.0);

        let seconds = store.points(T0, T0 + 3 * MINUTE, Resolution::Seconds);
        assert_eq!(seconds.len(), 150);
        assert_eq!(seconds[0].time, T0);
        // Two finished minutes and the one being recorded.
        let minutes = store.points(T0, T0 + 3 * MINUTE, Resolution::Minutes);
        assert_eq!(minutes.len(), 3);
        assert_eq!(minutes[0].seconds, 60);
        assert_eq!(minutes[2].seconds, 30);
        assert_eq!(minutes[0].average.cpu, 20.0);

        let m = store.moment(T0 + 61 * SECOND, Resolution::Seconds).unwrap();
        assert_eq!(m.time, T0 + 61 * SECOND);
        assert_eq!(m.seconds, 1);
        assert_eq!(m.apps.len(), 2);
        assert_eq!(m.apps[0].info.title, "app:a title");
        assert_eq!(m.apps[0].cpu, 10.0);

        let m = store.moment(T0 + 61 * SECOND, Resolution::Minutes).unwrap();
        assert_eq!((m.time, m.seconds), (T0 + MINUTE, 60));
        // The minute still being recorded comes from memory.
        let m = store
            .moment(T0 + 130 * SECOND, Resolution::Minutes)
            .unwrap();
        assert_eq!((m.time, m.seconds), (T0 + 2 * MINUTE, 30));

        // Nothing was recorded an hour earlier.
        assert!(store.moment(T0 - HOUR, Resolution::Seconds).is_none());
        assert!(store.moment(T0 - HOUR, Resolution::Minutes).is_none());

        assert_eq!(
            names(dir.path()),
            vec!["history.lock", "m-20261209.seis", "s-2026120910.seis"]
        );
        assert!(store.disk_bytes() > 0);
    }

    #[test]
    fn repeated_and_slightly_earlier_samples_are_ignored() {
        let dir = TestDir::new("store-repeat");
        let mut store = Store::open(dir.path(), Options::default(), T0).unwrap();
        store.record(&tick(T0, 1.0)).unwrap();
        store.record(&tick(T0, 2.0)).unwrap();
        store.record(&tick(T0 - 500, 3.0)).unwrap();
        assert_eq!(
            store
                .points(T0 - MINUTE, T0 + MINUTE, Resolution::Seconds)
                .len(),
            1
        );
    }

    #[test]
    fn reopening_keeps_everything_and_rebuilds_lost_minutes() {
        let dir = TestDir::new("store-reopen");
        {
            let mut store = Store::open(dir.path(), Options::default(), T0).unwrap();
            // 2.5 minutes; the half minute is never summarised (as if Seismo crashed).
            run(&mut store, T0, 150, 30.0);
        }
        // Reopened 10 minutes later: the lost half minute is summarised from the seconds.
        let later = T0 + 10 * MINUTE;
        let mut store = Store::open(dir.path(), Options::default(), later).unwrap();
        let minutes = store.points(T0, later, Resolution::Minutes);
        assert_eq!(minutes.len(), 3);
        assert_eq!(minutes[2].time, T0 + 2 * MINUTE);
        assert_eq!(minutes[2].seconds, 30);
        let m = store
            .moment(T0 + 2 * MINUTE + 5 * SECOND, Resolution::Minutes)
            .unwrap();
        assert_eq!(m.apps[0].info.id, "app:a");
        assert_eq!(store.points(T0, later, Resolution::Seconds).len(), 150);

        // Recording goes on, and a third open sees no duplicate minutes.
        run(&mut store, later, 61, 10.0);
        drop(store);
        let store = Store::open(dir.path(), Options::default(), later + 5 * MINUTE).unwrap();
        let minutes = store.points(T0, later + 5 * MINUTE, Resolution::Minutes);
        let times: Vec<Millis> = minutes.iter().map(|p| p.time).collect();
        let mut unique = times.clone();
        unique.dedup();
        assert_eq!(times, unique);
        assert_eq!(times.len(), 5);
    }

    #[test]
    fn a_restart_within_the_same_minute_continues_that_minute() {
        let dir = TestDir::new("store-same-minute");
        {
            let mut store = Store::open(dir.path(), Options::default(), T0).unwrap();
            run(&mut store, T0, 20, 40.0);
        }
        let mut store = Store::open(dir.path(), Options::default(), T0 + 25 * SECOND).unwrap();
        run(&mut store, T0 + 25 * SECOND, 40, 40.0);
        let minutes = store.points(T0, T0 + 2 * MINUTE, Resolution::Minutes);
        assert_eq!(minutes.len(), 2);
        assert_eq!(minutes[0].seconds, 20 + 35);
    }

    #[test]
    fn only_one_store_per_folder() {
        let dir = TestDir::new("store-lock");
        let _first = Store::open(dir.path(), Options::default(), T0).unwrap();
        assert!(matches!(
            Store::open(dir.path(), Options::default(), T0),
            Err(OpenError::Locked)
        ));
    }

    #[test]
    fn old_files_are_deleted_and_old_entries_forgotten() {
        let dir = TestDir::new("store-retention");
        let mut store = Store::open(dir.path(), eager(), T0).unwrap();
        run(&mut store, T0, 120, 5.0);
        // 26 hours later, one more minute: yesterday's files are out of the 24 hours.
        let later = T0 + 26 * HOUR;
        run(&mut store, later, 61, 5.0);
        // Yesterday's minutes file covers up to midnight, which is still within the last
        // 24 hours, so it stays on disk; its old minutes are no longer shown.
        assert_eq!(
            names(dir.path()),
            vec![
                "history.lock",
                "m-20261209.seis",
                "m-20261210.seis",
                "s-2026121012.seis"
            ]
        );
        assert!(store.points(T0, later + HOUR, Resolution::Minutes)[0].time >= later);
        assert_eq!(store.earliest(), Some(later));

        // Seconds files go after two hours, minutes stay for the retention.
        let later2 = later + 3 * HOUR;
        run(&mut store, later2, 61, 5.0);
        let files = names(dir.path());
        assert!(files.contains(&"m-20261210.seis".to_string()));
        assert!(!files.contains(&"s-2026121012.seis".to_string()));
        // A day later, yesterday's file is wholly out of the 24 hours.
        run(&mut store, later + DAY, 61, 5.0);
        assert!(!names(dir.path()).contains(&"m-20261209.seis".to_string()));
        assert!(store.earliest_second().unwrap() >= later2);
    }

    #[test]
    fn retention_can_be_shortened() {
        let dir = TestDir::new("store-shorter");
        let mut store = Store::open(dir.path(), eager(), T0).unwrap();
        run(&mut store, T0, 61, 5.0);
        let now = T0 + 23 * HOUR;
        run(&mut store, now, 61, 5.0);
        assert_eq!(
            store.points(T0, now + HOUR, Resolution::Minutes)[0].time,
            T0
        );
        store.set_options(
            Options {
                retention_hours: 6,
                ..Options::default()
            },
            now + MINUTE,
        );
        assert!(store.points(T0, now + HOUR, Resolution::Minutes)[0].time >= now);
    }

    #[test]
    fn the_size_cap_deletes_the_oldest_days_first() {
        let dir = TestDir::new("store-cap");
        let mut store = Store::open(
            dir.path(),
            Options {
                retention_hours: 24 * 7,
                cap_bytes: u64::MAX,
                settle_minutes: 0,
            },
            T0,
        )
        .unwrap();
        for day in 0..3 {
            run(&mut store, T0 + day * DAY, 61, 5.0);
        }
        assert_eq!(
            names(dir.path())
                .iter()
                .filter(|n| n.starts_with("m-"))
                .count(),
            3
        );
        let one_day = std::fs::metadata(dir.path().join("m-20261209.seis"))
            .unwrap()
            .len();
        store.set_options(
            Options {
                retention_hours: 24 * 7,
                cap_bytes: store.disk_bytes() - one_day,
                settle_minutes: 0,
            },
            T0 + 2 * DAY + MINUTE,
        );
        let files = names(dir.path());
        assert!(!files.contains(&"m-20261209.seis".to_string()), "{files:?}");
        assert!(files.contains(&"m-20261211.seis".to_string()));
    }

    #[test]
    fn files_dated_in_the_future_are_kept() {
        let dir = TestDir::new("store-future");
        {
            let mut store = Store::open(dir.path(), eager(), T0 + 30 * DAY).unwrap();
            run(&mut store, T0 + 30 * DAY, 61, 5.0);
        }
        // The clock was 30 days ahead and has been corrected; or it is wrong now. Either
        // way the files stay until their time has passed.
        let mut store = Store::open(dir.path(), eager(), T0).unwrap();
        run(&mut store, T0, 61, 5.0);
        assert_eq!(
            names(dir.path()),
            vec![
                "history.lock",
                "m-20261209.seis",
                "m-20270108.seis",
                "s-2026120910.seis",
                "s-2027010810.seis"
            ]
        );
    }

    #[test]
    fn a_wrong_clock_at_start_up_deletes_nothing() {
        let dir = TestDir::new("store-wrong-clock");
        {
            let mut store = Store::open(dir.path(), Options::default(), T0).unwrap();
            run(&mut store, T0, 61, 5.0);
        }
        let before = names(dir.path());
        // The PC starts with its clock two days behind, then 30 days ahead.
        for now in [T0 - 2 * DAY, T0 + 30 * DAY] {
            let mut store = Store::open(dir.path(), Options::default(), now).unwrap();
            // A few minutes of recording, fewer than settle_minutes.
            run(&mut store, now, 5 * 60, 5.0);
            drop(store);
            let after = names(dir.path());
            for name in &before {
                assert!(after.contains(name), "{name} was deleted at {now}");
            }
        }
        // Once the clock is right, the 30-days-ahead files from the last run are simply
        // in the future, and kept.
        let store = Store::open(dir.path(), Options::default(), T0 + MINUTE).unwrap();
        assert!(store.earliest().is_some());
    }

    #[test]
    fn the_clock_going_back_does_not_duplicate_minutes() {
        let dir = TestDir::new("store-back");
        let mut store = Store::open(dir.path(), Options::default(), T0).unwrap();
        run(&mut store, T0, 10 * 60, 5.0);
        // The clock steps back 5 minutes and recording goes on.
        run(&mut store, T0 + 5 * MINUTE, 10 * 60, 5.0);
        let times: Vec<Millis> = store
            .points(T0, T0 + HOUR, Resolution::Minutes)
            .iter()
            .map(|p| p.time)
            .collect();
        let mut unique = times.clone();
        unique.dedup();
        assert_eq!(times, unique);
        drop(store);
        let store = Store::open(dir.path(), Options::default(), T0 + HOUR).unwrap();
        let times: Vec<Millis> = store
            .points(T0, T0 + HOUR, Resolution::Minutes)
            .iter()
            .map(|p| p.time)
            .collect();
        let mut unique = times.clone();
        unique.dedup();
        assert_eq!(times, unique);
    }

    #[test]
    fn events_are_stored_and_survive_a_restart() {
        let dir = TestDir::new("store-events");
        {
            let mut store = Store::open(dir.path(), Options::default(), T0).unwrap();
            run(&mut store, T0, 40, 97.0);
            // Still going on: shown, but not stored yet.
            assert_eq!(store.events().len(), 1);
            run(&mut store, T0 + 40 * SECOND, 15, 5.0);
            let events = store.events();
            assert_eq!(events.len(), 1);
            assert_eq!(events[0].metric, Metric::Cpu);
            assert_eq!(events[0].start, T0);
            assert_eq!(events[0].end, T0 + 40 * SECOND);
            assert_eq!(events[0].app_title, "app:a title");
            // A second event is still going on when the store is closed.
            run(&mut store, T0 + 55 * SECOND, 40, 99.0);
        }
        let store = Store::open(dir.path(), Options::default(), T0 + 5 * MINUTE).unwrap();
        let events = store.events();
        assert_eq!(events.len(), 2);
        assert_eq!(events[1].peak, 99.0);
    }

    #[test]
    fn damaged_and_foreign_files_do_not_stop_the_history() {
        let dir = TestDir::new("store-damaged");
        std::fs::write(dir.path().join("s-2026120909.seis"), b"garbage").unwrap();
        std::fs::write(dir.path().join("m-20261208.seis"), b"").unwrap();
        std::fs::write(dir.path().join("notes.txt"), b"not ours").unwrap();
        std::fs::write(dir.path().join("s-99999999.seis"), b"bad name").unwrap();
        let mut store = Store::open(dir.path(), Options::default(), T0).unwrap();
        run(&mut store, T0, 61, 5.0);
        assert_eq!(store.points(T0, T0 + MINUTE, Resolution::Seconds).len(), 61);
        // Files that are not ours are never touched.
        assert!(dir.path().join("notes.txt").exists());
        assert!(dir.path().join("s-99999999.seis").exists());
    }

    #[test]
    fn clearing_deletes_every_history_file() {
        let dir = TestDir::new("store-clear");
        let mut store = Store::open(dir.path(), Options::default(), T0).unwrap();
        run(&mut store, T0, 90, 5.0);
        store.clear().unwrap();
        assert_eq!(names(dir.path()), vec!["history.lock"]);
        assert!(store.points(T0, T0 + HOUR, Resolution::Minutes).is_empty());
        assert!(store.earliest().is_none());
        run(&mut store, T0 + 2 * MINUTE, 5, 5.0);
        assert_eq!(store.points(T0, T0 + HOUR, Resolution::Seconds).len(), 5);
    }

    #[test]
    fn an_hour_of_seconds_stays_small() {
        let dir = TestDir::new("store-size");
        let mut store = Store::open(dir.path(), Options::default(), T0).unwrap();
        for s in 0..3600 {
            let mut t = tick(T0 + s * SECOND, 30.0);
            t.apps = (0..20).map(|i| app(&format!("app:{i}"), 1.0)).collect();
            store.record(&t).unwrap();
        }
        let bytes = store.disk_bytes();
        // About 330 bytes per second for 20 apps, plus 60 minute summaries.
        assert!(bytes < 1_400_000, "{bytes} bytes");
        let seconds = std::fs::metadata(dir.path().join("s-2026120910.seis"))
            .unwrap()
            .len();
        assert!(seconds > 900_000, "{seconds} bytes");
    }
}
