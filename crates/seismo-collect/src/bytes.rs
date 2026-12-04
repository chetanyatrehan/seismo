//! Bounds-checked reads from buffers that Windows filled in.
//!
//! Windows returns many results as one block of bytes holding C structs, with pointers that
//! point back into the same block. Instead of casting the block to Rust structs (which would
//! need `unsafe`), Seismo reads each field at its documented offset. Every read checks the
//! buffer length, so a short or corrupt buffer gives `None`, never a crash.

pub fn u16_at(buf: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        buf.get(at..at.checked_add(2)?)?.try_into().ok()?,
    ))
}

pub fn u32_at(buf: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        buf.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
}

pub fn u64_at(buf: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(
        buf.get(at..at.checked_add(8)?)?.try_into().ok()?,
    ))
}

/// Reads `byte_len` bytes of UTF-16 text that a pointer inside the buffer points to.
/// `base` is the address of `buf[0]`. Returns `None` if the text is not inside the buffer.
pub fn utf16_at_pointer(buf: &[u8], base: usize, pointer: u64, byte_len: usize) -> Option<String> {
    let start = usize::try_from(pointer).ok()?.checked_sub(base)?;
    let bytes = buf.get(start..start.checked_add(byte_len)?)?;
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .collect();
    Some(String::from_utf16_lossy(&units))
}

/// Reads NUL-terminated UTF-16 text that a pointer inside the buffer points to.
pub fn utf16z_at_pointer(buf: &[u8], base: usize, pointer: u64) -> Option<String> {
    let start = usize::try_from(pointer).ok()?.checked_sub(base)?;
    let rest = buf.get(start..)?;
    let units: Vec<u16> = rest
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .take_while(|&u| u != 0)
        .collect();
    // Without a terminating NUL inside the buffer the text is cut off: reject it.
    if units.len() * 2 >= rest.len() {
        return None;
    }
    Some(String::from_utf16_lossy(&units))
}

/// Text from a UTF-16 buffer of fixed size, up to the first NUL.
pub fn utf16z(units: &[u16]) -> String {
    let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_little_endian_numbers() {
        let buf = [1, 0, 2, 0, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(u16_at(&buf, 0), Some(1));
        assert_eq!(u32_at(&buf, 2), Some(2));
        assert_eq!(u64_at(&buf, 6), Some(3));
    }

    #[test]
    fn reads_past_the_end_are_none() {
        let buf = [0u8; 4];
        assert_eq!(u32_at(&buf, 1), None);
        assert_eq!(u64_at(&buf, 0), None);
        assert_eq!(
            u16_at(&buf, usize::MAX),
            None,
            "no overflow on huge offsets"
        );
    }

    #[test]
    fn follows_pointers_into_the_same_buffer() {
        let mut buf = vec![0u8; 8];
        buf.extend("hi".encode_utf16().flat_map(u16::to_le_bytes));
        buf.extend([0, 0]);
        let base = 0x1000;
        assert_eq!(
            utf16_at_pointer(&buf, base, 0x1008, 4).as_deref(),
            Some("hi")
        );
        assert_eq!(utf16z_at_pointer(&buf, base, 0x1008).as_deref(), Some("hi"));
    }

    #[test]
    fn pointers_outside_the_buffer_are_rejected() {
        let buf = vec![0u8; 16];
        assert_eq!(
            utf16_at_pointer(&buf, 0x1000, 0x0fff, 2),
            None,
            "before the start"
        );
        assert_eq!(
            utf16_at_pointer(&buf, 0x1000, 0x100f, 4),
            None,
            "runs past the end"
        );
        assert_eq!(
            utf16z_at_pointer(&buf, 0x1000, 0x2000),
            None,
            "after the end"
        );
    }

    #[test]
    fn text_without_a_terminator_is_rejected() {
        let buf: Vec<u8> = "abc".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(utf16z_at_pointer(&buf, 0, 0), None);
    }

    #[test]
    fn fixed_buffers_stop_at_the_first_nul() {
        let mut units: Vec<u16> = "C:\\Windows".encode_utf16().collect();
        units.extend([0, 65, 66]);
        assert_eq!(utf16z(&units), "C:\\Windows");
    }
}
