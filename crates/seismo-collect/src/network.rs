//! Bytes received and sent by the PC's network adapters, from the adapters' own counters
//! (`GetIfTable2`). This only reads counters that Windows keeps; Seismo opens no network
//! connection.

use windows::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GetIfTable2, MIB_IF_ROW2, MIB_IF_TABLE2,
};

/// Totals since the adapters started, summed over the hardware adapters that are up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NetworkTotals {
    pub received: u64,
    pub sent: u64,
    /// Number of adapters counted.
    pub adapters: u32,
}

/// `IfOperStatusUp` in IF_OPER_STATUS.
const OPER_STATUS_UP: i32 = 1;
/// The "HardwareInterface" bit in the row's interface flags: a real adapter, not a filter,
/// loopback or other software interface.
const HARDWARE_INTERFACE: u8 = 1;

pub fn network_totals() -> Option<NetworkTotals> {
    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    // SAFETY: `table` is a live local; on success Windows allocates the table, which is
    // freed below with FreeMibTable.
    if unsafe { GetIfTable2(&mut table) }.is_err() || table.is_null() {
        return None;
    }
    // SAFETY: GetIfTable2 succeeded, so `table` points to a valid table header that stays
    // allocated until FreeMibTable below.
    let count = unsafe { (*table).NumEntries } as usize;
    // SAFETY: as above. The rows start at the `Table` field. Taking its address from the raw
    // pointer (not from a reference to the one-element array) keeps every row in bounds.
    let first = unsafe { std::ptr::addr_of!((*table).Table) }.cast::<MIB_IF_ROW2>();
    // SAFETY: Windows wrote `count` rows one after another from `first`, all inside the
    // table's allocation, which stays alive until FreeMibTable.
    let rows = unsafe { std::slice::from_raw_parts(first, count) };
    let mut totals = NetworkTotals::default();
    for row in rows {
        let hardware = row.InterfaceAndOperStatusFlags._bitfield & HARDWARE_INTERFACE != 0;
        if hardware && row.OperStatus.0 == OPER_STATUS_UP {
            totals.received = totals.received.saturating_add(row.InOctets);
            totals.sent = totals.sent.saturating_add(row.OutOctets);
            totals.adapters += 1;
        }
    }
    // SAFETY: frees the table allocated by GetIfTable2, once; `rows` is not used after this.
    unsafe { FreeMibTable(table.cast()) };
    Some(totals)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_adapter_counters() {
        let a = network_totals().expect("the adapter table can be read without admin");
        let b = network_totals().unwrap();
        assert!(
            b.received >= a.received && b.sent >= a.sent,
            "counters only grow"
        );
    }
}
