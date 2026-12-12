//! Plain HID output/input reports (used by the VIA and Fractal drivers; Razer uses feature reports).

use std::time::{Duration, Instant};

pub trait Hid: Send {
    fn write(&mut self, data: &[u8]) -> bool;
    /// Reads one input report into `buf`; returns its length, 0 on timeout.
    fn read(&mut self, buf: &mut [u8], timeout_ms: i32) -> Option<usize>;
}

impl Hid for hidapi::HidDevice {
    fn write(&mut self, data: &[u8]) -> bool {
        hidapi::HidDevice::write(self, data).is_ok()
    }
    fn read(&mut self, buf: &mut [u8], timeout_ms: i32) -> Option<usize> {
        self.read_timeout(buf, timeout_ms).ok()
    }
}

/// Sends `out`, then waits up to `timeout` for an input report that `accept` likes.
/// Unrelated reports (button events and the like) are skipped.
pub fn request(h: &mut dyn Hid, out: &[u8], size: usize, timeout: Duration, accept: impl Fn(&[u8]) -> bool) -> Option<Vec<u8>> {
    let mut buf = vec![0u8; size.max(65)];
    while let Some(n) = h.read(&mut buf, 0) {
        if n == 0 {
            break; // drain stale reports
        }
    }
    if !h.write(out) {
        return None;
    }
    let start = Instant::now();
    while start.elapsed() < timeout {
        let left = timeout.saturating_sub(start.elapsed()).as_millis().max(1) as i32;
        let n = h.read(&mut buf, left)?;
        if n == 0 {
            continue;
        }
        if accept(&buf[..n]) {
            return Some(buf[..n].to_vec());
        }
    }
    None
}
