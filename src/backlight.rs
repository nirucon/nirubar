//! Backlight levels on a perceptual scale, and software dimming below the
//! hardware floor (NIRUWM 0.45.0).
//!
//! The kernel's backlight value is linear in PWM duty, which the eye sees as
//! almost all of the change happening near the bottom: the old linear
//! `brightnessctl set N%` steps did little between 40 and 100 % and jumped at
//! the end. NIRUWM maps percent to the raw value with the same exponential
//! curve as `brightnessctl -e` (exponent 4): raw = floor + (p / 100)^4 x
//! (max - floor). The raw floor is 1, never 0, so no step can switch a panel
//! off.
//!
//! Many laptop panels (amdgpu on HP models, for example) still give about 5 %
//! of the real backlight at raw 0, which is too bright in a dark room. With
//! `[brightness] dim_below_floor = true` (the default) the lowest part of the
//! scale, 0 to 9 %, keeps the backlight at its floor and dims the picture in
//! software through the X gamma ramps: 0 % is a factor of 0.45 (clearly
//! visible, never black), 5 % is 0.725, 10 % is the hardware floor at full
//! picture. The hardware curve then runs from 10 to 100 %. Night light and
//! the dimming share one gamma call (colour temperature x dim factor), so
//! neither undoes the other.
//!
//! This file is the same in NIRUWM and NIRUBAR (src/backlight.rs in both),
//! so niructl's on-screen display and the bar always show the same percent
//! for the same backlight; the shared table in the tests pins it.

use std::path::{Path, PathBuf};

/// `brightnessctl -e`'s default exponent.
pub const EXPONENT: f64 = 4.0;
/// Percent below which the picture is dimmed in software (when enabled).
pub const DIM_ZONE: u32 = 10;
/// The software factor at 0 %: dim, but clearly visible.
pub const DIM_FLOOR: f64 = 0.45;

/// The lowest raw value NIRUWM writes: 1 when the device has more than one
/// step, so a panel that switches off at 0 never goes black.
pub fn min_raw(max: u64) -> u64 {
    u64::from(max >= 2)
}

/// Where on the perceptual scale (0.0..=1.0) a raw value lies.
pub fn perceptual(raw: u64, max: u64) -> f64 {
    let lo = min_raw(max);
    if max <= lo {
        return 1.0;
    }
    let linear = raw.saturating_sub(lo) as f64 / (max - lo) as f64;
    linear.clamp(0.0, 1.0).powf(1.0 / EXPONENT)
}

/// The raw value for a point on the perceptual scale.
pub fn raw_for(perceptual: f64, max: u64) -> u64 {
    let lo = min_raw(max);
    if max <= lo {
        return max;
    }
    let linear = perceptual.clamp(0.0, 1.0).powf(EXPONENT);
    (lo + (linear * (max - lo) as f64).round() as u64).min(max)
}

/// The percent shown for a raw value and a software dim factor (1.0 = none).
pub fn percent(raw: u64, max: u64, dim_below_floor: bool, dim: f64) -> u32 {
    if !dim_below_floor {
        return (100.0 * perceptual(raw, max)).round() as u32;
    }
    if dim < 0.999 && raw <= min_raw(max) {
        let p = f64::from(DIM_ZONE) * (dim - DIM_FLOOR) / (1.0 - DIM_FLOOR);
        return (p.round().max(0.0) as u32).min(DIM_ZONE - 1);
    }
    DIM_ZONE + (f64::from(100 - DIM_ZONE) * perceptual(raw, max)).round() as u32
}

/// What a percent means for the device: its raw value and the software dim
/// factor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Level {
    pub raw: u64,
    pub dim: f64,
}

pub fn level(percent: u32, max: u64, dim_below_floor: bool) -> Level {
    let p = percent.min(100);
    if !dim_below_floor {
        return Level {
            raw: raw_for(f64::from(p) / 100.0, max),
            dim: 1.0,
        };
    }
    if p < DIM_ZONE {
        return Level {
            raw: min_raw(max),
            dim: DIM_FLOOR + (1.0 - DIM_FLOOR) * f64::from(p) / f64::from(DIM_ZONE),
        };
    }
    Level {
        raw: raw_for(f64::from(p - DIM_ZONE) / f64::from(100 - DIM_ZONE), max),
        dim: 1.0,
    }
}

/// One step up (`delta` > 0) or down from the current state. A device with
/// few raw steps could round a step to the value it already has: then it
/// moves by one raw unit, so a key press always changes something until the
/// end of the scale.
pub fn step(raw: u64, max: u64, dim_below_floor: bool, dim: f64, delta: i32) -> Level {
    let now = percent(raw, max, dim_below_floor, dim) as i32;
    let target = (now + delta).clamp(0, 100) as u32;
    let mut next = level(target, max, dim_below_floor);
    let same = next.raw == raw && (next.dim - dim).abs() < 0.001;
    if same && next.dim >= 0.999 {
        if delta > 0 && raw < max {
            next.raw = raw + 1;
        } else if delta < 0 && raw > min_raw(max) {
            next.raw = raw - 1;
        }
    }
    next
}

/// A backlight device in sysfs.
#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub name: String,
    pub dir: PathBuf,
    pub raw: u64,
    pub max: u64,
}

/// The sysfs class folder; tests point `NIRUCTL_BACKLIGHT_DIR` at a fake.
pub fn class_dir() -> PathBuf {
    std::env::var_os("NIRUCTL_BACKLIGHT_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/sys/class/backlight"))
}

fn read_u64(path: &Path) -> Option<u64> {
    std::fs::read_to_string(path).ok()?.trim().parse().ok()
}

/// `*` and `?` wildcards, as brightnessctl's `-d` takes them.
pub fn glob(pattern: &str, name: &str) -> bool {
    fn go(p: &[u8], n: &[u8]) -> bool {
        match (p.first(), n.first()) {
            (None, None) => true,
            (Some(b'*'), _) => go(&p[1..], n) || (!n.is_empty() && go(p, &n[1..])),
            (Some(b'?'), Some(_)) => go(&p[1..], &n[1..]),
            (Some(a), Some(b)) if a == b => go(&p[1..], &n[1..]),
            _ => false,
        }
    }
    go(pattern.as_bytes(), name.as_bytes())
}

/// The first device (by name) that matches `wanted` (empty: any). NIRUBAR
/// takes the first device by name too.
pub fn find(root: &Path, wanted: &str) -> Option<Device> {
    let mut names: Vec<String> = std::fs::read_dir(root)
        .ok()?
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
        .into_iter()
        .filter(|n| wanted.is_empty() || glob(wanted, n))
        .find_map(|name| {
            let dir = root.join(&name);
            let max = read_u64(&dir.join("max_brightness")).filter(|m| *m > 0)?;
            let raw = read_u64(&dir.join("brightness"))?;
            Some(Device {
                name,
                dir,
                raw: raw.min(max),
                max,
            })
        })
}

/// Which X server this is: the display and its lock file (pid and start
/// time). A dim factor written for an earlier X server (an old login) does
/// not count, since that server's gamma ramps are gone.
pub fn display_id() -> String {
    let display = std::env::var("DISPLAY").unwrap_or_default();
    let number: String = display
        .rsplit(':')
        .next()
        .unwrap_or("")
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    let lock = PathBuf::from(format!("/tmp/.X{number}-lock"));
    let pid = std::fs::read_to_string(&lock)
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    let started = std::fs::metadata(&lock)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs().to_string())
        .unwrap_or_default();
    format!("{display}/{pid}/{started}")
}

/// `$XDG_STATE_HOME/niruwm/brightness/dim`: "FACTOR DISPLAY-ID". Its own
/// folder, so NIRUBAR watches only this file.
pub fn dim_path() -> PathBuf {
    std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/state")
        })
        .join("niruwm/brightness/dim")
}

/// The software dim factor in force on this X server (1.0: none).
pub fn read_dim() -> f64 {
    parse_dim(
        &std::fs::read_to_string(dim_path()).unwrap_or_default(),
        &display_id(),
    )
}

pub fn parse_dim(text: &str, id: &str) -> f64 {
    let mut words = text.split_whitespace();
    match (
        words.next().and_then(|f| f.parse::<f64>().ok()),
        words.next(),
    ) {
        (Some(f), Some(owner)) if owner == id && f.is_finite() => f.clamp(DIM_FLOOR, 1.0),
        _ => 1.0,
    }
}

pub fn write_dim(dim: f64) -> std::io::Result<()> {
    let path = dim_path();
    if dim >= 0.999 {
        return match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, format!("{dim:.3} {}\n", display_id()))?;
    std::fs::rename(tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The same table is in NIRUBAR's status.rs: both must show the same
    /// percent. (raw, max, dim_below_floor, dim, percent)
    pub const SHARED: &[(u64, u64, bool, f64, u32)] = &[
        (65535, 65535, true, 1.0, 100),
        (1, 65535, true, 1.0, 10),
        (0, 65535, true, 1.0, 10),
        (1, 65535, true, 0.45, 0),
        (1, 65535, true, 0.725, 5),
        (4096, 65535, true, 1.0, 55),
        (32768, 65535, true, 1.0, 86),
        (65535, 65535, false, 1.0, 100),
        (1, 65535, false, 1.0, 0),
        (4096, 65535, false, 1.0, 50),
        (1200, 19200, false, 1.0, 50),
        (255, 255, true, 1.0, 100),
        (5000, 65535, true, 0.45, 57),
    ];

    #[test]
    fn the_shared_table_holds() {
        for &(raw, max, zone, dim, want) in SHARED {
            assert_eq!(
                percent(raw, max, zone, dim),
                want,
                "{raw}/{max} {zone} {dim}"
            );
        }
    }

    #[test]
    fn ends_of_the_scale() {
        for max in [1u64, 7, 255, 937, 19200, 65535, 120000] {
            for zone in [false, true] {
                assert_eq!(level(100, max, zone).raw, max);
                assert_eq!(level(0, max, zone).raw, min_raw(max));
                assert_eq!(percent(max, max, zone, 1.0), 100);
            }
            assert_eq!(percent(min_raw(max), max, false, 1.0), 0);
        }
        assert_eq!(level(0, 65535, true).dim, DIM_FLOOR);
        assert!(level(9, 65535, true).dim < 1.0);
        assert_eq!(level(10, 65535, true), Level { raw: 1, dim: 1.0 });
    }

    #[test]
    fn round_trip_on_a_fine_device() {
        for zone in [false, true] {
            for p in 0..=100u32 {
                let l = level(p, 65535, zone);
                // From 8 % of the hardware curve up it is exact; below, the
                // first few raw values are all there is.
                let back = percent(l.raw, 65535, zone, l.dim);
                let hw = if zone { p.saturating_sub(DIM_ZONE) } else { p };
                if hw == 0 || hw >= 8 || (zone && p < DIM_ZONE) {
                    assert_eq!(back, p, "{p} {zone}");
                } else {
                    // The first raw steps are coarse on the eye's scale.
                    assert!(back.abs_diff(p) <= 7, "{p} {zone}: {back}");
                }
            }
        }
    }

    #[test]
    fn monotonic() {
        for max in [7u64, 255, 65535] {
            for zone in [false, true] {
                let mut last = (0, 0.0);
                for p in 0..=100 {
                    let l = level(p, max, zone);
                    assert!(
                        l.raw > last.0 || (l.raw == last.0 && l.dim >= last.1),
                        "{max} {p}"
                    );
                    last = (l.raw, l.dim);
                }
                let mut last = 0;
                for raw in 0..=max.min(5000) {
                    let p = percent(raw, max, zone, 1.0);
                    assert!(p >= last);
                    last = p;
                }
            }
        }
    }

    #[test]
    fn exponential_like_brightnessctl() {
        // brightnessctl -e set 50% on max 65535 writes 4096 (0.5^4 x 65535).
        assert_eq!(raw_for(0.5, 65535), 4097);
        assert_eq!(level(50, 65535, false).raw, 4097);
        // The bottom half of the scale is the bottom 6 % of the raw range.
        assert!(level(50, 65535, false).raw < 65535 * 7 / 100);
    }

    #[test]
    fn steps_always_move_and_stop_at_the_ends() {
        for max in [7u64, 255, 65535] {
            for zone in [false, true] {
                let (mut raw, mut dim) = (min_raw(max), if zone { DIM_FLOOR } else { 1.0 });
                let mut seen = 0;
                while percent(raw, max, zone, dim) < 100 {
                    let l = step(raw, max, zone, dim, 5);
                    assert!(l.raw > raw || l.dim > dim, "stuck at {raw}/{max} {dim}");
                    raw = l.raw;
                    dim = l.dim;
                    seen += 1;
                    assert!(seen <= 40);
                }
                assert_eq!(raw, max);
                let l = step(raw, max, zone, dim, 5);
                assert_eq!((l.raw, l.dim), (max, 1.0));
                while percent(raw, max, zone, dim) > 0 && seen < 200 {
                    let l = step(raw, max, zone, dim, -5);
                    assert!(l.raw < raw || l.dim < dim);
                    raw = l.raw;
                    dim = l.dim;
                    seen += 1;
                }
                assert_eq!(raw, min_raw(max));
                assert_eq!(dim, if zone { DIM_FLOOR } else { 1.0 });
            }
        }
    }

    #[test]
    fn dim_belongs_to_one_x_server() {
        assert_eq!(parse_dim("0.600 :0/123/456\n", ":0/123/456"), 0.6);
        assert_eq!(parse_dim("0.600 :0/123/456\n", ":0/999/789"), 1.0);
        assert_eq!(parse_dim("0.1 :0/1/2", ":0/1/2"), DIM_FLOOR);
        assert_eq!(parse_dim("", ":0/1/2"), 1.0);
        assert_eq!(parse_dim("nan :0/1/2", ":0/1/2"), 1.0);
    }

    #[test]
    fn finds_devices_by_name_and_pattern() {
        let root = std::env::temp_dir().join(format!("niruwm-backlight-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for (name, raw, max) in [("intel_backlight", "100", "200"), ("acpi_video0", "3", "0")] {
            std::fs::create_dir_all(root.join(name)).unwrap();
            std::fs::write(root.join(name).join("brightness"), raw).unwrap();
            std::fs::write(root.join(name).join("max_brightness"), max).unwrap();
        }
        // acpi_video0 sorts first but has no range.
        assert_eq!(find(&root, "").unwrap().name, "intel_backlight");
        assert_eq!(find(&root, "intel*").unwrap().raw, 100);
        assert!(find(&root, "amdgpu_bl?").is_none());
        let _ = std::fs::remove_dir_all(&root);
    }
}
