//! A small safe wrapper around PDH, the Windows performance counters (the numbers behind
//! Performance Monitor and Task Manager's GPU and disk graphs). No admin rights needed.
//!
//! Rate counters such as "bytes per second" need two collections to produce a value, so
//! the first `collect` after adding a counter gives no values for them.

use windows::Win32::System::Performance::{
    PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA, PdhAddEnglishCounterW, PdhCloseQuery,
    PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhOpenQueryW,
};
use windows::core::{HSTRING, PCWSTR};

use crate::bytes::{u32_at, u64_at, utf16z_at_pointer};

/// One open PDH query with its counters. Closed on drop.
pub struct Query {
    handle: PDH_HQUERY,
    counters: Vec<PDH_HCOUNTER>,
    buffer: Vec<u8>,
}

/// A counter added to a query.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CounterId(usize);

impl Query {
    pub fn new() -> Option<Self> {
        let mut handle = PDH_HQUERY::default();
        // SAFETY: a null data source means live data; `handle` is a live local that receives
        // the query, which `Drop` closes.
        let status = unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut handle) };
        (status == 0).then_some(Self {
            handle,
            counters: Vec::new(),
            buffer: vec![0; 64 * 1024],
        })
    }

    /// Adds a counter by its English path, for example `\PhysicalDisk(_Total)\% Idle Time`.
    /// A `*` instance matches every instance.
    pub fn add(&mut self, path: &str) -> Option<CounterId> {
        let wide = HSTRING::from(path);
        let mut counter = PDH_HCOUNTER::default();
        // SAFETY: the query is open, `wide` outlives the call, and `counter` is a live local.
        let status = unsafe { PdhAddEnglishCounterW(self.handle, &wide, 0, &mut counter) };
        if status != 0 {
            return None;
        }
        self.counters.push(counter);
        Some(CounterId(self.counters.len() - 1))
    }

    /// Takes one reading of every counter in the query.
    pub fn collect(&self) -> bool {
        // SAFETY: the query is open.
        unsafe { PdhCollectQueryData(self.handle) == 0 }
    }

    /// Every instance of a counter with a valid value, as (instance name, value).
    pub fn values(&mut self, id: CounterId) -> Vec<(String, f64)> {
        let counter = self.counters[id.0];
        loop {
            let mut size = self.buffer.len() as u32;
            let mut count = 0u32;
            // SAFETY: the buffer pointer and `size` describe `self.buffer`, which is alive,
            // unaliased and not moved during the call; `size` and `count` are live locals.
            let status = unsafe {
                PdhGetFormattedCounterArrayW(
                    counter,
                    PDH_FMT_DOUBLE,
                    &mut size,
                    &mut count,
                    Some(self.buffer.as_mut_ptr().cast()),
                )
            };
            if status == PDH_MORE_DATA {
                self.buffer.resize(size as usize + 4096, 0);
                continue;
            }
            if status != 0 {
                return Vec::new();
            }
            return parse_items(&self.buffer, self.buffer.as_ptr() as usize, count as usize);
        }
    }
}

impl Drop for Query {
    fn drop(&mut self) {
        // SAFETY: the query was opened by `new` and is closed only here; closing it also
        // removes its counters.
        unsafe { PdhCloseQuery(self.handle) };
    }
}

// PDH_FMT_COUNTERVALUE_ITEM_W on 64-bit Windows: a name pointer, then the status (u32,
// padded to 8) and the value union (8 bytes).
const ITEM_SIZE: usize = 24;
const NAME_PTR: usize = 0;
const STATUS: usize = 8;
const VALUE: usize = 16;

/// Parses `count` items; names are pointers into the same buffer. Items whose status is not
/// valid (for example a rate counter on its first reading) are left out.
fn parse_items(buf: &[u8], base: usize, count: usize) -> Vec<(String, f64)> {
    (0..count)
        .filter_map(|i| {
            let at = i * ITEM_SIZE;
            // PDH_CSTATUS_VALID_DATA is 0 and PDH_CSTATUS_NEW_DATA is 1.
            if u32_at(buf, at + STATUS)? > 1 {
                return None;
            }
            let name = utf16z_at_pointer(buf, base, u64_at(buf, at + NAME_PTR)?)?;
            let value = f64::from_bits(u64_at(buf, at + VALUE)?);
            value.is_finite().then_some((name, value))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_items_and_skips_invalid_ones() {
        let base = 0x30_0000;
        let mut buf = vec![0u8; 2 * ITEM_SIZE];
        for (i, (name, status, value)) in [("_Total", 0u32, 42.5f64), ("C:", 0xC0000BC6, 1.0)]
            .iter()
            .enumerate()
        {
            let ptr = (base + buf.len()) as u64;
            buf.extend(name.encode_utf16().flat_map(u16::to_le_bytes));
            buf.extend([0, 0]);
            let at = i * ITEM_SIZE;
            buf[at..at + 8].copy_from_slice(&ptr.to_le_bytes());
            buf[at + STATUS..at + STATUS + 4].copy_from_slice(&status.to_le_bytes());
            buf[at + VALUE..at + VALUE + 8].copy_from_slice(&value.to_bits().to_le_bytes());
        }
        assert_eq!(
            parse_items(&buf, base, 2),
            vec![("_Total".to_string(), 42.5)]
        );
    }

    #[test]
    fn reads_a_real_counter() {
        let mut q = Query::new().expect("PDH opens without admin");
        let idle = q
            .add(r"\PhysicalDisk(_Total)\% Idle Time")
            .expect("the disk counter exists");
        assert!(q.collect());
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert!(q.collect());
        let values = q.values(idle);
        assert_eq!(values.len(), 1, "{values:?}");
        assert!(values[0].1 >= 0.0);
    }
}
