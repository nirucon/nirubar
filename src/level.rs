//! The microphone's input level, only while its panel is open.
//!
//! A `pw-record` of the default source at 8 kHz, mono, 16 bit, written raw
//! to a pipe; a reader thread keeps the peak of each 50 ms block, and the
//! panel reads it 15 times a second. The stream is named "Peak detect" (as
//! pavucontrol's meters are), so the privacy dot does not count it as a
//! recording. Dropping the meter ends `pw-record` at once. Nothing of this
//! runs while the panel is closed.

use std::io::Read;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// How often the panel repaints a live row.
pub const EVERY: Duration = Duration::from_millis(66);

pub struct Meter {
    child: Option<Child>,
    /// The level as f32 bits, 0..=1.
    level: Arc<AtomicU32>,
    /// `NIRUBAR_LEVEL_FIXTURE`: a fixed level for tests and screenshots.
    fixture: Option<f32>,
}

/// A block's peak as a meter position: -60 dBFS at the left, 0 at the right.
pub fn position(peak: i16) -> f32 {
    let p = f32::from(peak.unsigned_abs().min(32767)) / 32767.0;
    if p <= 0.001 {
        return 0.0;
    }
    ((20.0 * p.log10() + 60.0) / 60.0).clamp(0.0, 1.0)
}

/// The largest absolute sample of a block of little-endian s16.
pub fn peak(block: &[u8]) -> i16 {
    block
        .chunks_exact(2)
        .map(|b| i16::from_le_bytes([b[0], b[1]]).saturating_abs())
        .max()
        .unwrap_or(0)
}

impl Meter {
    /// Start reading the default input, or None without `pw-record`.
    pub fn start() -> Option<Self> {
        if let Some(v) = std::env::var("NIRUBAR_LEVEL_FIXTURE")
            .ok()
            .and_then(|v| v.parse::<f32>().ok())
        {
            return Some(Self {
                child: None,
                level: Arc::new(AtomicU32::new(0)),
                fixture: Some(v.clamp(0.0, 1.0)),
            });
        }
        let program = crate::wmstate::find_in_path("pw-record")?;
        let mut cmd = Command::new(program);
        let parent = std::process::id();
        // SAFETY: prctl and getppid are async-signal-safe; the recorder dies
        // with the bar.
        unsafe {
            cmd.pre_exec(move || {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                if libc::getppid() as u32 != parent {
                    return Err(std::io::Error::from_raw_os_error(libc::ECHILD));
                }
                Ok(())
            });
        }
        let mut child = cmd
            .args([
                "--rate",
                "8000",
                "--channels",
                "1",
                "--format",
                "s16",
                "--raw",
                "--latency",
                "50ms",
                "-P",
                "{ media.name = \"Peak detect\" application.name = \"NIRUBAR level\" node.dont-reconnect = true }",
                "-",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let mut out = child.stdout.take()?;
        let level = Arc::new(AtomicU32::new(0));
        let shared = level.clone();
        std::thread::Builder::new()
            .name("nirubar-level".into())
            .spawn(move || {
                // 50 ms at 8 kHz, 2 bytes a sample.
                let mut block = [0u8; 800];
                let mut shown = 0.0f32;
                while out.read_exact(&mut block).is_ok() {
                    let now = position(peak(&block));
                    // Fast up, slower down, the way a meter moves.
                    shown = if now >= shown {
                        now
                    } else {
                        (shown - 0.06).max(now)
                    };
                    shared.store(shown.to_bits(), Ordering::Relaxed);
                }
            })
            .ok()?;
        Some(Self {
            child: Some(child),
            level,
            fixture: None,
        })
    }

    pub fn level(&self) -> f32 {
        self.fixture
            .unwrap_or_else(|| f32::from_bits(self.level.load(Ordering::Relaxed)))
    }
}

impl Drop for Meter {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peaks_become_meter_positions() {
        assert_eq!(peak(&[]), 0);
        let block: Vec<u8> = [100i16, -2000, 300]
            .iter()
            .flat_map(|s| s.to_le_bytes())
            .collect();
        assert_eq!(peak(&block), 2000);
        assert_eq!(peak(&i16::MIN.to_le_bytes()), i16::MAX);
        assert_eq!(position(0), 0.0);
        assert_eq!(position(i16::MAX), 1.0);
        // -20 dBFS is two thirds of the way.
        let p = position(3277);
        assert!((p - 2.0 / 3.0).abs() < 0.01, "{p}");
        assert!(position(10) < position(100));
    }
}
