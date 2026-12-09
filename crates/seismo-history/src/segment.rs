//! One history file: reading all of it, reading one record, and appending.

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

use crate::codec::{
    self, AppInfo, Decoded, FRAME_LEN, HEADER_LEN, HeaderCheck, Record, Sample, check_header,
    decode_at,
};

/// Everything good in a file.
#[derive(Debug, Default)]
pub struct Scan {
    /// The step of the file's level, in seconds.
    pub step_secs: u32,
    /// The records, each with the offset it starts at.
    pub records: Vec<(u64, Record)>,
    /// The length of the good part: the header and every record up to the first damaged
    /// one. The writer cuts the file back to this length.
    pub good_len: u64,
    /// The latest names of each app number.
    pub apps: HashMap<u32, AppInfo>,
}

/// Why a file cannot be used.
#[derive(Debug, PartialEq, Eq)]
pub enum ScanError {
    /// Written by a newer Seismo; left alone.
    NewerVersion(u16),
    /// No valid header: not a history file, or cut short when it was created.
    Damaged,
}

/// Reads the records of a whole file held in memory.
pub fn scan_bytes(bytes: &[u8]) -> Result<Scan, ScanError> {
    let step_secs = match check_header(bytes) {
        HeaderCheck::Ok(step) => step,
        HeaderCheck::NewerVersion(v) => return Err(ScanError::NewerVersion(v)),
        HeaderCheck::Damaged => return Err(ScanError::Damaged),
    };
    let mut scan = Scan {
        step_secs,
        good_len: HEADER_LEN as u64,
        ..Default::default()
    };
    let mut at = HEADER_LEN;
    while let Decoded::Record(record, next) = decode_at(bytes, at) {
        if let Record::App(index, info) = &record {
            scan.apps.insert(*index, info.clone());
        }
        scan.records.push((at as u64, record));
        at = next;
        scan.good_len = next as u64;
    }
    Ok(scan)
}

/// Reads and scans a file. A missing file is an `io::Error` of kind `NotFound`.
pub fn scan_file(path: &Path) -> io::Result<Result<Scan, ScanError>> {
    Ok(scan_bytes(&std::fs::read(path)?))
}

/// Reads the one record that starts at `offset`, or `None` if it is not a good record.
pub fn read_record(path: &Path, offset: u64) -> io::Result<Option<Record>> {
    let mut f = File::open(path)?;
    f.seek(SeekFrom::Start(offset))?;
    let mut frame = [0u8; FRAME_LEN];
    if f.read_exact(&mut frame).is_err() {
        return Ok(None);
    }
    let Some(len) = codec::body_len(&frame) else {
        return Ok(None);
    };
    let mut bytes = Vec::with_capacity(FRAME_LEN + len);
    bytes.extend_from_slice(&frame);
    bytes.resize(FRAME_LEN + len, 0);
    if f.read_exact(&mut bytes[FRAME_LEN..]).is_err() {
        return Ok(None);
    }
    Ok(match decode_at(&bytes, 0) {
        Decoded::Record(record, _) => Some(record),
        _ => None,
    })
}

/// Appends records to one file. Holds the file open; no other program may write to it
/// while it is open.
pub struct Writer {
    file: File,
    len: u64,
    /// App numbers by row ID, and the names last written for each.
    ids: HashMap<String, u32>,
    apps: HashMap<u32, AppInfo>,
    /// The number the next new app gets.
    next_index: u32,
}

/// An app as given to [`Writer::write_sample`]: its names and what it used.
pub struct AppEntry<'a> {
    pub info: &'a AppInfo,
    pub cpu: f32,
    pub memory: u64,
    pub gpu: f32,
    pub processes: u16,
}

impl Writer {
    /// Opens a file to append to, creating it with a header if it is missing, empty or has
    /// a damaged header. A damaged tail (a record cut short by a crash) is cut off first.
    /// Fails with `InvalidData` for a file from a newer version, which is left alone.
    pub fn open(path: &Path, step_secs: u32) -> io::Result<(Writer, Scan)> {
        let mut file = open_exclusive(path)?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        let scan = match scan_bytes(&bytes) {
            Ok(scan) if scan.step_secs == step_secs => scan,
            Err(ScanError::NewerVersion(v)) => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("history file written by a newer Seismo (format {v})"),
                ));
            }
            // Wrong level, no header, or cut short at creation: start the file again.
            Ok(_) | Err(ScanError::Damaged) => {
                file.set_len(0)?;
                file.seek(SeekFrom::Start(0))?;
                file.write_all(&codec::header(step_secs))?;
                Scan {
                    step_secs,
                    good_len: HEADER_LEN as u64,
                    ..Default::default()
                }
            }
        };
        // Cut off a damaged tail, so new records follow the last good one.
        if scan.good_len < bytes.len() as u64 {
            file.set_len(scan.good_len)?;
        }
        file.seek(SeekFrom::Start(scan.good_len))?;
        let ids = scan
            .apps
            .iter()
            .map(|(index, info)| (info.id.clone(), *index))
            .collect();
        let next_index = scan.apps.keys().max().map_or(0, |&i| i.saturating_add(1));
        let writer = Writer {
            file,
            len: scan.good_len,
            ids,
            apps: scan.apps.clone(),
            next_index,
        };
        Ok((writer, scan))
    }

    /// The file's length so far.
    pub fn file_len(&self) -> u64 {
        self.len
    }

    /// The latest names of each app number in this file.
    pub fn apps(&self) -> &HashMap<u32, AppInfo> {
        &self.apps
    }

    /// Writes `bytes` (whole records) with one call, and returns the offset they start at.
    fn append(&mut self, bytes: &[u8]) -> io::Result<u64> {
        let at = self.len;
        self.file.write_all(bytes)?;
        self.len += bytes.len() as u64;
        Ok(at)
    }

    /// Writes a sample, preceded by the names of any app this file has not seen yet (or
    /// whose names changed), all in one write. Returns the sample's offset.
    pub fn write_sample(
        &mut self,
        time: i64,
        seconds: u16,
        average: codec::Totals,
        peak: codec::Totals,
        entries: &[AppEntry<'_>],
    ) -> io::Result<u64> {
        let mut bytes = Vec::new();
        let mut apps = Vec::with_capacity(entries.len());
        // Names written in this call, by row ID, so an app listed twice gets one number.
        let mut written: HashMap<&str, (u32, &AppInfo)> = HashMap::new();
        let mut next = self.next_index;
        for e in entries {
            let known = written
                .get(e.info.id.as_str())
                .map(|&(i, info)| (i, info))
                .or_else(|| {
                    let i = *self.ids.get(&e.info.id)?;
                    Some((i, self.apps.get(&i)?))
                });
            let index = match known {
                Some((i, info)) if info == e.info => i,
                Some((i, _)) => {
                    bytes.extend_from_slice(&codec::encode_app(i, e.info));
                    written.insert(&e.info.id, (i, e.info));
                    i
                }
                None => {
                    let i = next;
                    next = next.saturating_add(1);
                    bytes.extend_from_slice(&codec::encode_app(i, e.info));
                    written.insert(&e.info.id, (i, e.info));
                    i
                }
            };
            apps.push(codec::AppUse {
                app: index,
                cpu: e.cpu,
                memory: e.memory,
                gpu: e.gpu,
                processes: e.processes,
            });
        }
        let names_len = bytes.len() as u64;
        bytes.extend_from_slice(&codec::encode_sample(&Sample {
            time,
            seconds,
            average,
            peak,
            apps,
        }));
        let at = self.append(&bytes)?;
        // Only remember the names once they are on disk.
        for (id, (i, info)) in written {
            self.ids.insert(id.to_string(), i);
            self.apps.insert(i, info.clone());
        }
        self.next_index = next;
        Ok(at + names_len)
    }

    /// Writes an event and returns its offset.
    pub fn write_event(&mut self, event: &codec::Event) -> io::Result<u64> {
        self.append(&codec::encode_event(event))
    }
}

/// Opens a file for reading and appending that other programs may read but not write or
/// delete while it is open.
fn open_exclusive(path: &Path) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    // FILE_SHARE_READ: others may read the file, but not write to it or delete it.
    const FILE_SHARE_READ: u32 = 0x0000_0001;
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(FILE_SHARE_READ)
        .open(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::{Event, Metric, Totals};
    use crate::testdir::TestDir;

    fn info(id: &str, title: &str) -> AppInfo {
        AppInfo {
            id: id.into(),
            title: title.into(),
            image: format!("{id}.exe"),
            path: None,
        }
    }

    fn totals(cpu: f32) -> Totals {
        Totals {
            cpu,
            memory_used: 1024,
            memory_total: 2048,
            gpu: 0.0,
        }
    }

    fn entry(info: &AppInfo, cpu: f32) -> AppEntry<'_> {
        AppEntry {
            info,
            cpu,
            memory: 4096,
            gpu: 0.0,
            processes: 1,
        }
    }

    #[test]
    fn writes_and_reads_back_samples_events_and_names() {
        let dir = TestDir::new("segment-roundtrip");
        let path = dir.path().join("s.seis");
        let chrome = info("app:chrome", "chrome.exe");
        let code = info("app:code", "Visual Studio Code");
        let (mut w, scan) = Writer::open(&path, 1).unwrap();
        assert!(scan.records.is_empty());
        let a = w
            .write_sample(1_000, 1, totals(10.0), totals(10.0), &[entry(&chrome, 5.0)])
            .unwrap();
        // The title arrives later; the new names are written once, before the sample.
        let chrome2 = info("app:chrome", "Google Chrome");
        let b = w
            .write_sample(
                2_000,
                1,
                totals(20.0),
                totals(20.0),
                &[entry(&chrome2, 7.0), entry(&code, 1.0)],
            )
            .unwrap();
        let c = w
            .write_sample(
                3_000,
                1,
                totals(30.0),
                totals(30.0),
                &[entry(&chrome2, 9.0)],
            )
            .unwrap();
        let event = Event {
            metric: Metric::Cpu,
            start: 1_000,
            end: 3_000,
            peak: 30.0,
            app_id: "app:chrome".into(),
            app_title: "Google Chrome".into(),
        };
        w.write_event(&event).unwrap();
        let len = w.file_len();
        drop(w);

        assert_eq!(std::fs::metadata(&path).unwrap().len(), len);
        let scan = scan_file(&path).unwrap().unwrap();
        assert_eq!(scan.good_len, len);
        // Names: chrome (1), chrome renamed (1), code (1); samples 3; event 1.
        assert_eq!(scan.records.len(), 7);
        assert_eq!(scan.apps[&0].title, "Google Chrome");
        assert_eq!(scan.apps[&1].title, "Visual Studio Code");
        let offsets: Vec<u64> = scan
            .records
            .iter()
            .filter(|(_, r)| matches!(r, Record::Sample(_)))
            .map(|(o, _)| *o)
            .collect();
        assert_eq!(offsets, vec![a, b, c]);
        let Some(Record::Sample(s)) = read_record(&path, b).unwrap() else {
            panic!("no sample at {b}")
        };
        assert_eq!(s.time, 2_000);
        assert_eq!(s.apps.len(), 2);
        assert_eq!(s.apps[1].app, 1);
        assert_eq!(read_record(&path, b + 1).unwrap(), None);
        assert_eq!(read_record(&path, len + 100).unwrap(), None);
    }

    #[test]
    fn new_apps_in_one_sample_get_different_numbers_and_names_are_written_once() {
        let dir = TestDir::new("segment-many");
        let path = dir.path().join("s.seis");
        let infos: Vec<AppInfo> = (0..5).map(|i| info(&format!("app:{i}"), "x")).collect();
        let (mut w, _) = Writer::open(&path, 1).unwrap();
        for t in 0..3 {
            // The first app is listed twice; it must still get one number.
            let mut entries: Vec<AppEntry<'_>> = infos.iter().map(|i| entry(i, 1.0)).collect();
            entries.push(entry(&infos[0], 2.0));
            w.write_sample(t, 1, totals(1.0), totals(1.0), &entries)
                .unwrap();
        }
        drop(w);
        let scan = scan_file(&path).unwrap().unwrap();
        let names = scan
            .records
            .iter()
            .filter(|(_, r)| matches!(r, Record::App(..)))
            .count();
        assert_eq!(names, 5);
        let Record::Sample(last) = &scan.records.last().unwrap().1 else {
            panic!()
        };
        let numbers: Vec<u32> = last.apps.iter().map(|a| a.app).collect();
        assert_eq!(numbers, vec![0, 1, 2, 3, 4, 0]);
    }

    #[test]
    fn reopening_keeps_app_numbers_and_appends() {
        let dir = TestDir::new("segment-reopen");
        let path = dir.path().join("s.seis");
        let chrome = info("app:chrome", "Google Chrome");
        let code = info("app:code", "Code");
        {
            let (mut w, _) = Writer::open(&path, 1).unwrap();
            w.write_sample(1, 1, totals(1.0), totals(1.0), &[entry(&chrome, 1.0)])
                .unwrap();
        }
        let (mut w, scan) = Writer::open(&path, 1).unwrap();
        assert_eq!(scan.records.len(), 2);
        let at = w
            .write_sample(
                2,
                1,
                totals(1.0),
                totals(1.0),
                &[entry(&chrome, 1.0), entry(&code, 2.0)],
            )
            .unwrap();
        drop(w);
        let scan = scan_file(&path).unwrap().unwrap();
        // chrome's names are not written again; code gets number 1.
        assert_eq!(scan.records.len(), 4);
        let Some(Record::Sample(s)) = read_record(&path, at).unwrap() else {
            panic!()
        };
        assert_eq!(s.apps.iter().map(|a| a.app).collect::<Vec<_>>(), vec![0, 1]);
    }

    #[test]
    fn a_record_cut_short_by_a_crash_is_cut_off_before_appending() {
        let dir = TestDir::new("segment-crash");
        let path = dir.path().join("s.seis");
        let chrome = info("app:chrome", "Google Chrome");
        let good_len = {
            let (mut w, _) = Writer::open(&path, 1).unwrap();
            w.write_sample(1, 1, totals(1.0), totals(1.0), &[entry(&chrome, 1.0)])
                .unwrap();
            w.file_len()
        };
        // Half a record, as if the power went out during a write.
        let half = codec::encode_sample(&Sample {
            time: 2,
            seconds: 1,
            ..Default::default()
        });
        let mut f = OpenOptions::new().append(true).open(&path).unwrap();
        f.write_all(&half[..half.len() / 2]).unwrap();
        drop(f);
        assert_eq!(scan_file(&path).unwrap().unwrap().good_len, good_len);

        let (mut w, scan) = Writer::open(&path, 1).unwrap();
        assert_eq!(scan.records.len(), 2);
        assert_eq!(w.file_len(), good_len);
        w.write_sample(3, 1, totals(3.0), totals(3.0), &[entry(&chrome, 3.0)])
            .unwrap();
        drop(w);
        let scan = scan_file(&path).unwrap().unwrap();
        let times: Vec<i64> = scan
            .records
            .iter()
            .filter_map(|(_, r)| match r {
                Record::Sample(s) => Some(s.time),
                _ => None,
            })
            .collect();
        assert_eq!(times, vec![1, 3]);
    }

    #[test]
    fn a_file_without_a_header_starts_again() {
        let dir = TestDir::new("segment-noheader");
        let path = dir.path().join("s.seis");
        std::fs::write(&path, b"SEIS").unwrap();
        let (w, scan) = Writer::open(&path, 60).unwrap();
        assert!(scan.records.is_empty());
        assert_eq!(w.file_len(), HEADER_LEN as u64);
        drop(w);
        assert_eq!(scan_file(&path).unwrap().unwrap().step_secs, 60);
    }

    #[test]
    fn a_file_from_a_newer_version_is_left_alone() {
        let dir = TestDir::new("segment-newer");
        let path = dir.path().join("s.seis");
        let mut h = codec::header(1);
        h[8] = 99;
        std::fs::write(&path, h).unwrap();
        let err = Writer::open(&path, 1).err().unwrap();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert_eq!(std::fs::read(&path).unwrap(), h);
    }

    #[test]
    fn a_second_writer_cannot_open_the_same_file() {
        let dir = TestDir::new("segment-exclusive");
        let path = dir.path().join("s.seis");
        let (_w, _) = Writer::open(&path, 1).unwrap();
        assert!(Writer::open(&path, 1).is_err());
        // Readers still can.
        assert!(scan_file(&path).unwrap().is_ok());
    }
}
