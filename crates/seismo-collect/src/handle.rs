//! Owned Windows handles that close themselves.
//!
//! RAII: a handle is wrapped as soon as Windows returns it, and `Drop` closes it, so no
//! code path can forget to close one, including early returns and errors.

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Services::{CloseServiceHandle, SC_HANDLE};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_ACCESS_RIGHTS};

/// A process handle opened with `OpenProcess`.
pub struct ProcessHandle(HANDLE);

impl ProcessHandle {
    /// Opens a process with the given rights. Fails for processes the current user may not
    /// open, which is normal for many system processes.
    pub fn open(pid: u32, access: PROCESS_ACCESS_RIGHTS) -> windows::core::Result<Self> {
        // SAFETY: OpenProcess takes plain values and returns a new handle or an error. The
        // handle is owned by the returned wrapper and closed exactly once in `Drop`.
        let handle = unsafe { OpenProcess(access, false, pid)? };
        Ok(Self(handle))
    }

    pub fn raw(&self) -> HANDLE {
        self.0
    }
}

impl Drop for ProcessHandle {
    fn drop(&mut self) {
        // SAFETY: the handle came from OpenProcess, is owned only by this wrapper, and is
        // closed only here.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// A Service Control Manager handle.
pub struct ServiceManagerHandle(pub(crate) SC_HANDLE);

impl Drop for ServiceManagerHandle {
    fn drop(&mut self) {
        // SAFETY: the handle came from OpenSCManagerW, is owned only by this wrapper, and is
        // closed only here.
        let _ = unsafe { CloseServiceHandle(self.0) };
    }
}
