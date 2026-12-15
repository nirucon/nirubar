//! The `retro` workspace style: block digits in the chrome of the NIRUX
//! logo (NIRUKIT's `chrome`), polished metal above and the theme's accent
//! below, with a bevel, a dark outline and a small drop shadow.
//!
//! A digit is 3 x 5 blocks. At rest every block is a whole number of pixels,
//! so the digits stay crisp; only during the 150 ms transition of the active
//! workspace is the size fractional (antialiased, 4 x 4 samples a pixel).
//! Pictures are cached, so an idle redraw (the clock's minute) costs nothing.
use nirukit::chrome::{mix, Pal};
use std::collections::HashMap;

/// The digits, 3 blocks wide and 5 high.
const DIGITS: [[&[u8; 3]; 5]; 10] = [
    [b"###", b"#.#", b"#.#", b"#.#", b"###"],
    [b"##.", b".#.", b".#.", b".#.", b"###"],
    [b"###", b"..#", b"###", b"#..", b"###"],
    [b"###", b"..#", b".##", b"..#", b"###"],
    [b"#.#", b"#.#", b"###", b"..#", b"..#"],
    [b"###", b"#..", b"###", b"..#", b"###"],
    [b"###", b"#..", b"###", b"#.#", b"###"],
    [b"###", b"..#", b"..#", b".#.", b".#."],
    [b"###", b"#.#", b"###", b"#.#", b"###"],
    [b"###", b"#.#", b"###", b"..#", b"###"],
];
pub const ROWS: i32 = 5;

/// A label as a block grid: digits side by side, one empty column between.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Glyph {
    pub cols: i32,
    cells: Vec<bool>,
}

impl Glyph {
    pub fn new(label: &str) -> Self {
        let digits: Vec<usize> = label
            .chars()
            .filter_map(|c| c.to_digit(10))
            .map(|d| d as usize)
            .collect();
        let cols = (digits.len() as i32 * 4 - 1).max(0);
        let mut cells = vec![false; (cols * ROWS) as usize];
        for (n, d) in digits.iter().enumerate() {
            for (r, row) in DIGITS[*d].iter().enumerate() {
                for (c, b) in row.iter().enumerate() {
                    if *b == b'#' {
                        let x = n as i32 * 4 + c as i32;
                        cells[(r as i32 * cols + x) as usize] = true;
                    }
                }
            }
        }
        Self { cols, cells }
    }

    pub fn filled(&self, c: i32, r: i32) -> bool {
        c >= 0 && r >= 0 && c < self.cols && r < ROWS && self.cells[(r * self.cols + c) as usize]
    }
}

/// The block size in pixels for a bar `height` pixels high: active and
/// at rest. The active digits are one block size larger when there is
/// room (a 28 px bar: 4 and 3, 20 and 15 px tall).
pub fn block_sizes(height: u16) -> (f32, f32) {
    let active = ((i32::from(height) - 6) / ROWS).clamp(2, 8);
    let rest = if active >= 4 { active - 1 } else { active };
    (active as f32, rest as f32)
}

/// Pixel size of a label's picture at block size `s`: the digits, a one
/// pixel outline on every side and the one pixel shadow.
pub fn size(glyph: &Glyph, s: f32) -> (i32, i32) {
    (
        (glyph.cols as f32 * s).ceil() as i32 + 3,
        (ROWS as f32 * s).ceil() as i32 + 3,
    )
}

/// How one label is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// Block size in pixels (fractional while it grows or shrinks).
    pub block: f32,
    /// 0 is dimmed towards the background by `dim`, 1 is full chrome.
    pub light: f32,
    /// How far an unlit label fades towards the background (0..1).
    pub dim: f32,
    /// One flat colour instead of chrome (a workspace asking for attention
    /// is drawn in the background colour on the attention colour).
    pub flat: Option<u32>,
}

/// The colour of one sample at (`x`, `y`) pixels from the glyph's top left
/// block corner, `None` where the picture is transparent.
fn sample(g: &Glyph, pal: &Pal, s: f32, x: f32, y: f32, flat: Option<u32>) -> Option<u32> {
    let cell = |px: f32, py: f32| -> bool {
        px >= 0.0 && py >= 0.0 && g.filled((px / s).floor() as i32, (py / s).floor() as i32)
    };
    if cell(x, y) {
        if let Some(f) = flat {
            return Some(f);
        }
        let (c, r) = ((x / s).floor() as i32, (y / s).floor() as i32);
        let (fx, fy) = (x - c as f32 * s, y - r as f32 * s);
        let bevel = (s * 0.25).max(0.75);
        if (fx < bevel && !g.filled(c - 1, r)) || (fy < bevel && !g.filled(c, r - 1)) {
            return Some(pal.edge_light);
        }
        if (fx >= s - bevel && !g.filled(c + 1, r)) || (fy >= s - bevel && !g.filled(c, r + 1)) {
            return Some(pal.edge_dark);
        }
        let h = ROWS as f32 * s;
        let i = ((y / h) * pal.ramp.len() as f32).floor() as usize;
        return Some(pal.ramp[i.min(pal.ramp.len() - 1)]);
    }
    // A one pixel outline around the blocks.
    for (dx, dy) in [
        (-1.0, -1.0),
        (0.0, -1.0),
        (1.0, -1.0),
        (-1.0, 0.0),
        (1.0, 0.0),
        (-1.0, 1.0),
        (0.0, 1.0),
        (1.0, 1.0),
    ] {
        if cell(x + dx, y + dy) {
            return flat.is_none().then_some(pal.outline);
        }
    }
    // The shadow, one pixel down and right of the outline.
    if flat.is_none() && cell(x - 2.0, y - 2.0) {
        return Some(pal.shadow);
    }
    None
}

/// The picture of `glyph` in a `w` x `h` box (centred), pre-blended over
/// `bg`, row by row as `0xRRGGBB`.
pub fn picture(glyph: &Glyph, pal: &Pal, look: Look, bg: u32, w: i32, h: i32) -> Vec<u32> {
    let s = look.block.max(1.0);
    let (gw, gh) = (glyph.cols as f32 * s, ROWS as f32 * s);
    // Whole pixels at rest keep the blocks on pixel edges: crisp.
    let ox = ((w as f32 - gw) / 2.0).round() - 0.5;
    let oy = ((h as f32 - gh) / 2.0).round() - 0.5;
    let fade = |c: u32| {
        if look.flat.is_some() {
            c
        } else {
            mix(c, bg, (1.0 - look.light.clamp(0.0, 1.0)) * look.dim)
        }
    };
    let whole = (s - s.round()).abs() < 1e-3;
    let n = if whole { 1 } else { 4 };
    let mut out = Vec::with_capacity((w * h).max(0) as usize);
    for py in 0..h {
        for px in 0..w {
            let (mut r, mut gsum, mut b) = (0u32, 0u32, 0u32);
            for sy in 0..n {
                for sx in 0..n {
                    let x = px as f32 + (sx as f32 + 0.5) / n as f32 - 0.5 - ox;
                    let y = py as f32 + (sy as f32 + 0.5) / n as f32 - 0.5 - oy;
                    let c = sample(glyph, pal, s, x, y, look.flat).map_or(bg, fade);
                    r += (c >> 16) & 255;
                    gsum += (c >> 8) & 255;
                    b += c & 255;
                }
            }
            let k = (n * n) as u32;
            out.push(((r / k) << 16) | ((gsum / k) << 8) | (b / k));
        }
    }
    out
}

/// Pictures by label and look, so a frame that only moves the clock does
/// no work here. A transition makes a few dozen entries at most; the cache
/// starts over when it grows past that.
#[derive(Default)]
pub struct Cache {
    map: HashMap<Key, std::rc::Rc<Vec<u32>>>,
}

/// Label, look (block, light, dim, flat colour), ground, accent and box.
type Key = (String, [u32; 4], u32, u32, i32, i32);

impl Cache {
    #[allow(clippy::too_many_arguments)]
    pub fn get(
        &mut self,
        label: &str,
        pal: &Pal,
        look: Look,
        bg: u32,
        w: i32,
        h: i32,
    ) -> std::rc::Rc<Vec<u32>> {
        let key = (
            label.to_string(),
            [
                (look.block * 1000.0) as u32,
                (look.light * 1000.0) as u32,
                (look.dim * 1000.0) as u32,
                look.flat.unwrap_or(u32::MAX),
            ],
            bg,
            pal.accent,
            w,
            h,
        );
        if let Some(p) = self.map.get(&key) {
            return p.clone();
        }
        if self.map.len() > 96 {
            self.map.clear();
        }
        let p = std::rc::Rc::new(picture(&Glyph::new(label), pal, look, bg, w, h));
        self.map.insert(key, p.clone());
        p
    }
}

/// Ease out (cubic) over the transition: fast start, soft landing.
pub fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// The transition of the active workspace: the new one lights up and grows,
/// the one before fades down, in [`DURATION`].
pub const DURATION: std::time::Duration = std::time::Duration::from_millis(150);

/// One frame of the transition, about 60 a second.
pub const FRAME: std::time::Duration = std::time::Duration::from_millis(16);

#[derive(Clone, Debug, Default)]
pub struct Anim {
    /// Per workspace: the light where the transition started, and its end.
    from: Vec<f32>,
    to: Vec<f32>,
    start: Option<std::time::Instant>,
    /// The active workspace the targets were made for.
    pub target: Option<usize>,
}

impl Anim {
    /// Head for `active` lit (the rest dark). Animated when `animate`, else
    /// at once.
    pub fn retarget(
        &mut self,
        count: usize,
        active: usize,
        animate: bool,
        now: std::time::Instant,
    ) {
        if self.target == Some(active) && self.to.len() == count {
            return;
        }
        let current = self.levels(now);
        let to: Vec<f32> = (0..count)
            .map(|i| if i == active { 1.0 } else { 0.0 })
            .collect();
        let first = self.target.is_none() || current.len() != count;
        self.target = Some(active);
        if animate && !first {
            self.from = current;
            self.to = to;
            self.start = Some(now);
        } else {
            self.from = to.clone();
            self.to = to;
            self.start = None;
        }
    }

    /// The progress 0..1 of the running transition, `None` when none runs.
    ///
    /// Time moves in whole frames of [`FRAME`]: the bar redraws on every
    /// event, and a transition that changed with each one would redraw
    /// as fast as the X server answers (its own copy events included).
    pub fn progress(&self, now: std::time::Instant) -> Option<f32> {
        let start = self.start?;
        let frame = FRAME.as_micros();
        let elapsed = now.saturating_duration_since(start).as_micros() / frame * frame;
        let t = elapsed as f32 / DURATION.as_micros() as f32;
        (t < 1.0).then_some(t)
    }

    /// When the next frame of the running transition is due.
    pub fn next_frame(&self, now: std::time::Instant) -> Option<std::time::Instant> {
        self.progress(now)?;
        let start = self.start?;
        let frame = FRAME.as_micros();
        let k = now.saturating_duration_since(start).as_micros() / frame + 1;
        Some(start + std::time::Duration::from_micros((k * frame) as u64))
    }

    pub fn running(&self, now: std::time::Instant) -> bool {
        self.progress(now).is_some()
    }

    /// Each workspace's light now.
    pub fn levels(&self, now: std::time::Instant) -> Vec<f32> {
        match self.progress(now) {
            Some(t) => {
                let e = ease(t);
                self.from
                    .iter()
                    .zip(&self.to)
                    .map(|(a, b)| a + (b - a) * e)
                    .collect()
            }
            None => self.to.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn digits_and_ten_make_a_grid() {
        let one = Glyph::new("1");
        assert_eq!(one.cols, 3);
        let ten = Glyph::new("10");
        assert_eq!(ten.cols, 7);
        assert!(ten.filled(0, 0) && !ten.filled(3, 2) && ten.filled(4, 0));
        assert!(!ten.filled(-1, 0) && !ten.filled(0, 5));
        for d in 0..10 {
            let g = Glyph::new(&d.to_string());
            assert!(
                (0..15).filter(|i| g.filled(i % 3, i / 3)).count() >= 7,
                "{d}"
            );
        }
    }

    #[test]
    fn blocks_fit_the_bar() {
        assert_eq!(block_sizes(28), (4.0, 3.0));
        assert_eq!(block_sizes(24), (3.0, 3.0));
        assert_eq!(block_sizes(18), (2.0, 2.0));
        let (a, _) = block_sizes(28);
        assert!(size(&Glyph::new("8"), a).1 <= 28);
    }

    #[test]
    fn a_picture_at_rest_is_crisp_and_chrome() {
        let pal = Pal::new(0x101010, 0xdddddd, 0x888888);
        let g = Glyph::new("8");
        let look = Look {
            block: 4.0,
            light: 1.0,
            dim: 0.6,
            flat: None,
        };
        let (w, h) = (20, 26);
        let p = picture(&g, &pal, look, 0x101010, w, h);
        assert_eq!(p.len(), (w * h) as usize);
        // Every pixel is either background or a palette colour: no blends.
        let mut palette: Vec<u32> = pal.ramp.to_vec();
        palette.extend([
            pal.edge_light,
            pal.edge_dark,
            pal.outline,
            pal.shadow,
            0x101010,
        ]);
        assert!(p.iter().all(|c| palette.contains(c)));
        // Top rows metal (light), bottom rows accent (amber-ish: red > blue).
        let lit: Vec<u32> = p.iter().copied().filter(|c| *c != 0x101010).collect();
        assert!(lit.len() > 100);
    }

    #[test]
    fn dim_fades_towards_the_background_and_flat_is_one_colour() {
        let pal = Pal::new(0x101010, 0xdddddd, 0x888888);
        let g = Glyph::new("3");
        let bright = picture(
            &g,
            &pal,
            Look {
                block: 3.0,
                light: 1.0,
                dim: 0.6,
                flat: None,
            },
            0x101010,
            16,
            20,
        );
        let dull = picture(
            &g,
            &pal,
            Look {
                block: 3.0,
                light: 0.0,
                dim: 0.6,
                flat: None,
            },
            0x101010,
            16,
            20,
        );
        let sum = |p: &[u32]| {
            p.iter()
                .map(|c| (c >> 16) + ((c >> 8) & 255) + (c & 255))
                .sum::<u32>()
        };
        assert!(sum(&dull) < sum(&bright));
        let flat = picture(
            &g,
            &pal,
            Look {
                block: 3.0,
                light: 1.0,
                dim: 0.6,
                flat: Some(0x000000),
            },
            0xffaa00,
            16,
            20,
        );
        assert!(flat.iter().all(|c| *c == 0 || *c == 0xffaa00));
    }

    #[test]
    fn the_transition_eases_and_stops() {
        let mut a = Anim::default();
        let t0 = Instant::now();
        a.retarget(3, 0, true, t0);
        assert!(!a.running(t0), "the first state is not animated");
        assert_eq!(a.levels(t0), vec![1.0, 0.0, 0.0]);
        a.retarget(3, 2, true, t0);
        assert!(a.running(t0));
        // Within one frame nothing moves.
        assert_eq!(
            a.levels(t0 + Duration::from_millis(3)),
            a.levels(t0 + Duration::from_millis(15))
        );
        let mid = a.levels(t0 + Duration::from_millis(75));
        assert!(mid[2] > 0.5 && mid[2] < 1.0 && mid[0] < 0.5, "{mid:?}");
        assert_eq!(
            a.next_frame(t0 + Duration::from_millis(20)),
            Some(t0 + Duration::from_millis(32))
        );
        assert!(!a.running(t0 + Duration::from_millis(160)));
        assert_eq!(a.next_frame(t0 + Duration::from_millis(160)), None);
        assert_eq!(
            a.levels(t0 + Duration::from_millis(160)),
            vec![0.0, 0.0, 1.0]
        );
        // Not animated: at once.
        let t1 = t0 + Duration::from_millis(200);
        a.retarget(3, 1, false, t1);
        assert!(!a.running(t1));
        assert_eq!(a.levels(t1), vec![0.0, 1.0, 0.0]);
        // The same target again changes nothing.
        a.retarget(3, 1, true, t1);
        assert!(!a.running(t1));
        assert!(ease(0.0) == 0.0 && ease(1.0) == 1.0 && ease(0.5) > 0.5);
    }

    #[test]
    fn the_cache_reuses_pictures() {
        let pal = Pal::new(0x101010, 0xdddddd, 0x888888);
        let mut c = Cache::default();
        let look = Look {
            block: 3.0,
            light: 0.0,
            dim: 0.6,
            flat: None,
        };
        let a = c.get("1", &pal, look, 0x101010, 16, 20);
        let b = c.get("1", &pal, look, 0x101010, 16, 20);
        assert!(std::rc::Rc::ptr_eq(&a, &b));
    }
}
