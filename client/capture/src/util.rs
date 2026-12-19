//! Clock and event handle shared by all threads.

use windows::core::Result;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForSingleObject};

/// All timestamps are QPC in 100 ns units: the same clock WGC and WASAPI use.
pub const SEC: i64 = 10_000_000;

pub fn now() -> i64 {
    let (mut count, mut freq) = (0, 0);
    unsafe {
        let _ = QueryPerformanceFrequency(&mut freq);
        let _ = QueryPerformanceCounter(&mut count);
    }
    (count as i128 * SEC as i128 / freq.max(1) as i128) as i64
}

pub struct Event(pub HANDLE);
unsafe impl Send for Event {}
unsafe impl Sync for Event {}

impl Event {
    /// `manual` = stays set (a stop signal), otherwise one wait consumes it.
    pub fn new(manual: bool) -> Result<Self> {
        Ok(Self(unsafe { CreateEventW(None, manual, false, None)? }))
    }
    pub fn set(&self) {
        let _ = unsafe { SetEvent(self.0) };
    }
    /// True when the event fired before the timeout.
    pub fn wait(&self, ms: u32) -> bool {
        unsafe { WaitForSingleObject(self.0, ms) == WAIT_OBJECT_0 }
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}
