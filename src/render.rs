//! Small Unicode TrueType renderer with double buffering.
//!
//! Every frame is composed on a server-side pixmap and copied to the window
//! with a single `CopyArea`. Clearing the window and painting text in several
//! `put_image` calls makes a 60 Hz screen flicker on every redraw; a single
//! copy does not.
//!
//! Bilinear-quality antialiasing is done by blending each glyph's coverage
//! against the pixel already on the backing pixmap (X11 has no alpha blending
//! in `CopyArea`, so glyphs are uploaded pre-blended). The font, its glyph
//! masks and the `fc-match` answers come from NIRUKIT's text layer: the font
//! file is mapped rather than read, a repeated string skips rasterisation,
//! and a changing clock only blends its few changed glyphs.
use crate::config::{Config, Result};
use nirukit::text::{Size, Text};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use x11rb::{connection::Connection, protocol::xproto::*, rust_connection::RustConnection};

/// The text font of the bar, shared with its panels: (`font_path`, text).
type Shared = (Option<String>, Rc<RefCell<Text>>);

thread_local! {
    /// The bar's current text, so that a panel painted with the same font
    /// reuses its glyph masks instead of loading the font again.
    static CURRENT: RefCell<Option<Shared>> = const { RefCell::new(None) };
}

/// Set once a renderer exists: from then on [`drawable`] asks fontconfig.
/// Before (and in unit tests) every icon counts as drawable.
static FONTS_READY: AtomicBool = AtomicBool::new(false);

/// Per icon character: the font file fontconfig says has it (`None`: no
/// installed font does). Asked once per character, never on a redraw.
static COVERAGE: Mutex<Option<HashMap<char, Option<String>>>> = Mutex::new(None);

/// Characters waiting for fontconfig's answer, and the worker that asks.
static LOOKUP: Mutex<
    Option<(
        std::collections::HashSet<char>,
        std::sync::mpsc::Sender<char>,
    )>,
> = Mutex::new(None);

/// The best installed font file for `ch` by fontconfig's charset: for a
/// Nirufont icon a Nirufont (Mono Regular first), for an old glyph a Nerd
/// Font (Mono, Regular, JetBrainsMono first) over anything else. Unknown
/// characters are looked up by a worker thread, so a frame never waits
/// for `fc-list`: until the answer is in, the caller draws its fallback,
/// and the next repaint uses the font.
fn font_with(ch: char) -> Option<String> {
    if let Some(hit) = COVERAGE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashMap::new)
        .get(&ch)
    {
        return hit.clone();
    }
    let mut lookup = LOOKUP.lock().unwrap_or_else(|e| e.into_inner());
    let (pending, tx) = lookup.get_or_insert_with(|| {
        let (tx, rx) = std::sync::mpsc::channel::<char>();
        let _ = std::thread::Builder::new()
            .name("nirubar-fonts".into())
            .spawn(move || {
                for ch in rx {
                    let found = fc_list_file(ch);
                    COVERAGE
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .get_or_insert_with(HashMap::new)
                        .insert(ch, found);
                    if let Some((pending, _)) =
                        LOOKUP.lock().unwrap_or_else(|e| e.into_inner()).as_mut()
                    {
                        pending.remove(&ch);
                    }
                }
            });
        (std::collections::HashSet::new(), tx)
    });
    if pending.insert(ch) {
        let _ = tx.send(ch);
    }
    None
}

/// Ask fontconfig which installed font has `ch`.
fn fc_list_file(ch: char) -> Option<String> {
    std::process::Command::new("fc-list")
        .args([
            "--format",
            "%{file}\\n",
            &format!(":charset={:x}", u32::from(ch)),
        ])
        .stderr(std::process::Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| best_font_file(&String::from_utf8_lossy(&o.stdout), ch))
}

/// The file to draw an icon from, of the files fontconfig listed.
fn best_font_file(list: &str, ch: char) -> Option<String> {
    let nirufont_icon = nirukit::text::is_nirufont_icon(ch);
    let score = |f: &str| {
        let name = f.rsplit('/').next().unwrap_or(f);
        let mut s = 0;
        // Nirufont icons sit on Nirufont Mono's cell grid; the Solid
        // drawings are in every Nirufont file too.
        if nirufont_icon && name.starts_with("Nirufont") {
            s += 16;
            if name.starts_with("NirufontMono-") || name.starts_with("NirufontIcons-") {
                s += 1;
            }
        }
        if name.contains("NerdFont") || name.contains("Nerd Font") {
            s += 8;
        }
        if name.contains("Mono") {
            s += 4;
        }
        if name.contains("Regular") {
            s += 2;
        }
        if name.starts_with("JetBrainsMono") && !name.starts_with("JetBrainsMonoNL") {
            s += 1;
        }
        s
    };
    list.lines()
        .map(str::trim)
        .filter(|f| f.ends_with(".ttf") || f.ends_with(".otf"))
        .max_by_key(|f| (score(f), std::cmp::Reverse(f.len())))
        .map(str::to_string)
}

/// Whether the bar can draw every character of `icon`: from its font, its
/// symbol fallback or another installed font fontconfig finds. A glyph no
/// font has would be a blank box, so callers show a letter instead.
pub fn drawable(icon: &str) -> bool {
    if !FONTS_READY.load(Ordering::Relaxed) {
        return true;
    }
    icon.chars().all(|ch| {
        ch.is_ascii()
            || CURRENT.with(|c| {
                c.borrow()
                    .as_ref()
                    .is_some_and(|(_, text)| text.borrow_mut().has(ch))
            })
            || font_with(ch).is_some()
    })
}

/// `icon` when the bar can draw it, else `fallback` (a Font Awesome 4
/// glyph every NIRUX host has) when that draws, else nothing: never a blank
/// box and never a lone letter in place of an icon.
pub fn icon_or(icon: &str, fallback: &str) -> String {
    if !icon.is_empty() && drawable(icon) {
        return icon.to_string();
    }
    if !fallback.is_empty() && drawable(fallback) {
        return fallback.to_string();
    }
    String::new()
}

pub struct Renderer {
    /// The user's mono font, with an icons-only fallback (Nerd Fonts
    /// symbols package) for the glyphs it lacks. Kept separate so the text
    /// remains the user's mono font.
    text: Rc<RefCell<Text>>,
    size: Size,
    /// Advance of one character cell. The bar is monospaced on purpose.
    pub advance: i16,
    /// Full text height in pixels.
    pub line_height: i16,
    ascent: f32,
    image_byte_order: ImageOrder,
    depth: u8,
    back: Pixmap,
    back_width: u16,
    pub height: u16,
    /// Cells each icon glyph takes (see `cells`), measured once per glyph.
    icon_cells: RefCell<HashMap<char, i16>>,
    /// True when `back` is a window rather than a pixmap.
    direct: bool,
    /// Fonts loaded for icons the text font and its fallback lack, by file.
    extra: RefCell<HashMap<String, Option<Text>>>,
}

impl Renderer {
    /// Whether the loaded font can draw a glyph.
    ///
    /// A missing glyph renders as a blank box, so the bar checks the icons it
    /// is about to use and falls back to ASCII when the font lacks them.
    /// `ab_glyph` reports glyph id 0 for characters the font does not cover.
    pub fn has_glyph(&self, ch: char) -> bool {
        // Bound first: a temporary borrow in `a || b` lives to the end of the
        // statement, and with_extra borrows the text again.
        let own = self.text.borrow_mut().has(ch);
        own || self.with_extra(ch, |_| ()).is_some()
    }

    /// Run `f` with another installed font that has `ch`, when the text
    /// font and its symbol fallback lack it (found once through fontconfig).
    fn with_extra<R>(&self, ch: char, f: impl FnOnce(&mut Text) -> R) -> Option<R> {
        if ch.is_ascii() || !FONTS_READY.load(Ordering::Relaxed) {
            return None;
        }
        let own = self.text.borrow_mut().has(ch);
        if own {
            return None;
        }
        let file = font_with(ch)?;
        let mut extra = self.extra.borrow_mut();
        let text = extra
            .entry(file.clone())
            .or_insert_with(|| Text::new(Some(&file)).ok().map(Text::without_symbols))
            .as_mut()?;
        if !text.covers(ch) {
            return None;
        }
        Some(f(text))
    }

    /// A renderer that draws straight onto `target` with no backing pixmap.
    ///
    /// Popups are short-lived windows that are painted once, so a second
    /// buffer adds a copy without removing any flicker.
    pub fn direct(
        c: &RustConnection,
        root: Window,
        target: Window,
        font_path: Option<&str>,
        font_size: f32,
        width: u16,
        height: u16,
    ) -> Result<Self> {
        let cfg = Config {
            font_path: font_path.map(str::to_string),
            font_size,
            bar_height: height,
            ..Config::default()
        };
        Self::create(c, root, &cfg, width, Some(target))
    }

    pub fn new(c: &RustConnection, root: Window, cfg: &Config, width: u16) -> Result<Self> {
        Self::create(c, root, cfg, width, None)
    }

    fn create(
        c: &RustConnection,
        root: Window,
        cfg: &Config,
        width: u16,
        target: Option<Window>,
    ) -> Result<Self> {
        let text = match target {
            // A panel: the bar's font when it is the same one.
            Some(_) => CURRENT
                .with(|c| {
                    c.borrow()
                        .as_ref()
                        .filter(|(path, _)| *path == cfg.font_path)
                        .map(|(_, text)| text.clone())
                })
                .map_or_else(|| load_font(cfg).map(|t| Rc::new(RefCell::new(t))), Ok)?,
            // The bar, at its start and at every reload: the font is looked
            // up again, so a font installed since is found.
            None => {
                let text = Rc::new(RefCell::new(load_font(cfg)?));
                CURRENT.with(|c| *c.borrow_mut() = Some((cfg.font_path.clone(), text.clone())));
                text
            }
        };
        FONTS_READY.store(true, Ordering::Relaxed);
        let depth = c.get_geometry(root)?.reply()?.depth;
        if ![24, 32].contains(&depth)
            || !c
                .setup()
                .pixmap_formats
                .iter()
                .any(|f| f.depth == depth && f.bits_per_pixel == 32)
        {
            return Err("NIRUBAR currently requires a 24/32-bit TrueColor X screen".into());
        }
        let (size, advance) = {
            let mut t = text.borrow_mut();
            let size = t.size(cfg.font_size);
            (size, t.advance('M', size).ceil() as i16)
        };
        let line_height = size.height as i16;
        let ascent = size.ascent as f32;
        let back = match target {
            Some(window) => window,
            None => {
                let pixmap = c.generate_id()?;
                c.create_pixmap(depth, pixmap, root, width.max(1), cfg.bar_height)?;
                pixmap
            }
        };
        Ok(Self {
            text,
            size,
            advance,
            line_height,
            ascent,
            image_byte_order: c.setup().image_byte_order,
            depth,
            back,
            back_width: width.max(1),
            height: cfg.bar_height,
            icon_cells: RefCell::new(HashMap::new()),
            direct: target.is_some(),
            extra: RefCell::new(HashMap::new()),
        })
    }

    /// Release owned server storage before replacing a renderer on this connection.
    pub fn release(&self, c: &RustConnection) -> Result<()> {
        if !self.direct {
            c.free_pixmap(self.back)?;
        }
        Ok(())
    }

    /// Resize the backing pixmap when the bar width or height changes.
    pub fn resize(
        &mut self,
        c: &RustConnection,
        root: Window,
        width: u16,
        height: u16,
    ) -> Result<()> {
        let width = width.max(1);
        if width == self.back_width && height == self.height {
            return Ok(());
        }
        c.free_pixmap(self.back)?;
        let new = c.generate_id()?;
        c.create_pixmap(self.depth, new, root, width, height)?;
        self.back = new;
        self.back_width = width;
        self.height = height;
        Ok(())
    }

    /// Width of `text` on the bar: one cell per character, two for a wide icon.
    pub fn width(&self, text: &str) -> i16 {
        text.chars()
            .filter(|ch| !ch.is_control())
            .fold(0i16, |w, ch| {
                w.saturating_add(self.cells(ch).saturating_mul(self.advance))
            })
    }

    /// Cells a character takes on the bar.
    ///
    /// Text is one cell. Nerd Font icons (Private Use Areas) vary: many Font
    /// Awesome glyphs, such as the desktop, the grid and the sun, are wider
    /// than a cell, and drawn from the cell's left edge they cover the space
    /// after them, so the text seemed glued to the icon. An icon whose ink is
    /// clearly wider than a cell takes two cells and is centred in them,
    /// which leaves about the same gap after it as after a narrow icon. The
    /// width is measured on the installed font, so it holds for any Nerd Font
    /// version and on every distribution.
    pub fn cells(&self, ch: char) -> i16 {
        if !is_icon(ch) {
            return 1;
        }
        // Nirufont icons are drawn on the mono grid: 1 or 2 cells by design.
        if let Some(n) = nirukit::icons::cells(ch) {
            return i16::from(n);
        }
        if let Some(n) = self.icon_cells.borrow().get(&ch) {
            return *n;
        }
        let size = self.size;
        let ink = self
            .with_extra(ch, |t| t.ink_width(ch, size))
            .unwrap_or_else(|| self.text.borrow_mut().ink_width(ch, size));
        let n = wide_cells(ink, self.advance);
        // Measured again once fontconfig has answered for an icon the text
        // font lacks: the font it names may draw it wider.
        let own = self.text.borrow_mut().has(ch);
        let settled = own
            || COVERAGE
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_ref()
                .is_some_and(|m| m.contains_key(&ch));
        if settled {
            self.icon_cells.borrow_mut().insert(ch, n);
        }
        n
    }

    /// Pixels an icon really takes: its font's advance or its ink,
    /// whichever is wider, never less than one cell. Measured on the font
    /// that draws it, so a wide Font Awesome glyph gets its full width and a
    /// label placed after it never overlaps it.
    pub fn icon_advance(&self, ch: char) -> i16 {
        let size = self.size;
        let measure = |t: &mut Text| t.advance(ch, size).max(t.ink_width(ch, size));
        let px = self
            .with_extra(ch, measure)
            .unwrap_or_else(|| measure(&mut self.text.borrow_mut()));
        (px.ceil() as i16).max(self.advance)
    }

    /// Draw one icon centred in a column `width` pixels wide at `x`, with
    /// its baseline at `baseline` (popup rows).
    #[allow(clippy::too_many_arguments)]
    pub fn icon_in(
        &mut self,
        c: &RustConnection,
        gc: Gcontext,
        x: i16,
        width: i16,
        baseline: i16,
        ch: char,
        colour: u32,
        background: u32,
    ) -> Result<()> {
        self.glyph(c, gc, ch, x, Some(width), baseline, colour, background)
    }

    /// Paint the whole bar background.
    pub fn clear(&self, c: &RustConnection, gc: Gcontext, background: u32) -> Result<()> {
        c.change_gc(gc, &ChangeGCAux::new().foreground(background))?;
        c.poly_fill_rectangle(
            self.back,
            gc,
            &[Rectangle {
                x: 0,
                y: 0,
                width: self.back_width,
                height: self.height,
            }],
        )?;
        Ok(())
    }

    /// Fill one rectangle on the backing pixmap (active tag, separators).
    pub fn fill(
        &self,
        c: &RustConnection,
        gc: Gcontext,
        rect: Rectangle,
        colour: u32,
    ) -> Result<()> {
        if rect.width == 0 || rect.height == 0 {
            return Ok(());
        }
        c.change_gc(gc, &ChangeGCAux::new().foreground(colour))?;
        c.poly_fill_rectangle(self.back, gc, &[rect])?;
        Ok(())
    }

    /// Draw exactly one glyph with its visible outline centred in one
    /// monospaced cell. Nerd Font icons have different side bearings; using
    /// the advance alone makes a WiFi or Bluetooth glyph look off-centre
    /// between separators even though the cell is correct.
    #[allow(clippy::too_many_arguments)]
    pub fn single_glyph(
        &mut self,
        c: &RustConnection,
        gc: Gcontext,
        x: i16,
        ch: char,
        colour: u32,
        background: u32,
    ) -> Result<i16> {
        let baseline = self.centred_baseline();
        let span = self.cells(ch).saturating_mul(self.advance);
        self.glyph(c, gc, ch, x, Some(span), baseline, colour, background)?;
        Ok(x.saturating_add(span))
    }

    /// Draw one line of text with its baseline at `baseline`.
    ///
    /// Popups stack lines, so they place each baseline themselves instead of
    /// using the bar's single centred line.
    #[allow(clippy::too_many_arguments)]
    pub fn line(
        &mut self,
        c: &RustConnection,
        gc: Gcontext,
        x: i16,
        baseline: i16,
        text: &str,
        colour: u32,
        background: u32,
    ) -> Result<()> {
        let clip = i16::try_from(self.back_width).unwrap_or(i16::MAX);
        let mut pen = x;
        for ch in text.chars() {
            if ch.is_control() {
                continue;
            }
            // A wide icon (two cells) is centred in them, as on the bar.
            let cells = self.cells(ch);
            let span = cells.saturating_mul(self.advance);
            if pen.saturating_add(span) > clip {
                break;
            }
            let centre = (cells > 1).then_some(span);
            self.glyph(c, gc, ch, pen, centre, baseline, colour, background)?;
            pen = pen.saturating_add(span);
        }
        Ok(())
    }

    fn centred_baseline(&self) -> i16 {
        (i16::try_from(self.height)
            .unwrap_or(0)
            .saturating_sub(self.line_height))
        .div_euclid(2)
        .saturating_add(self.ascent.ceil() as i16)
    }

    /// Draw text at `x`, clipped so that nothing is painted at or past
    /// `clip_to`. Returns the pen position after the last drawn glyph.
    #[allow(clippy::too_many_arguments)] // One draw target and one paint spec.
    pub fn text(
        &mut self,
        c: &RustConnection,
        gc: Gcontext,
        x: i16,
        text: &str,
        colour: u32,
        background: u32,
        clip_to: i16,
    ) -> Result<i16> {
        let baseline = self.centred_baseline();
        let mut pen = x;
        for ch in text.chars() {
            if ch.is_control() {
                continue;
            }
            let cells = self.cells(ch);
            let span = cells.saturating_mul(self.advance);
            if pen.saturating_add(span) > clip_to {
                break;
            }
            // A wide icon is centred in its two cells.
            let centre = (cells > 1).then_some(span);
            self.glyph(c, gc, ch, pen, centre, baseline, colour, background)?;
            pen = pen.saturating_add(span);
        }
        Ok(pen)
    }

    /// Draw an ARGB32 icon in network byte order, scaled to a square with
    /// nearest-neighbour sampling and alpha-composited over `background`.
    ///
    /// SNI sends big-endian bytes (A, R, G, B) regardless of the host, so the
    /// channels are read by position and the result is re-encoded in the
    /// server's byte order, just like `blend` does for glyph coverage.
    #[allow(clippy::too_many_arguments)]
    pub fn argb(
        &self,
        c: &RustConnection,
        gc: Gcontext,
        x: i16,
        y: i16,
        size: u16,
        width: i32,
        height: i32,
        pixels: &[u8],
        background: u32,
    ) -> Result<()> {
        if size == 0 || width <= 0 || height <= 0 {
            return Ok(());
        }
        let Some(expected) = (width as usize)
            .checked_mul(height as usize)
            .and_then(|count| count.checked_mul(4))
        else {
            return Ok(());
        };
        if pixels.len() < expected {
            return Ok(());
        }
        let left = i32::from(x).max(0);
        let top = i32::from(y).max(0);
        let right = (i32::from(x) + i32::from(size)).min(i32::from(self.back_width));
        let bottom = (i32::from(y) + i32::from(size)).min(i32::from(self.height));
        let draw_width = (right - left).max(0) as u16;
        let draw_height = (bottom - top).max(0) as u16;
        if draw_width == 0 || draw_height == 0 {
            return Ok(());
        }

        let (br, bg_, bb) = split(background);
        let size = u32::from(size);
        let source_width = width as u32;
        let mut out = Vec::with_capacity(usize::from(draw_width) * usize::from(draw_height));
        for dy in 0..i32::from(draw_height) {
            let sy =
                (((top + dy - i32::from(y)) as u32) * height as u32 / size).min(height as u32 - 1);
            for dx in 0..i32::from(draw_width) {
                let sx = (((left + dx - i32::from(x)) as u32) * source_width / size)
                    .min(source_width - 1);
                let offset = ((sy as usize) * (width as usize) + (sx as usize)) * 4;
                let pixel = &pixels[offset..offset + 4];
                let alpha = u32::from(pixel[0]);
                if alpha == 0 {
                    out.push(background);
                    continue;
                }
                let mix = |foreground: u32, base: u32| {
                    ((foreground * alpha + base * (255 - alpha)) / 255) & 255
                };
                out.push(
                    (mix(u32::from(pixel[1]), br) << 16)
                        | (mix(u32::from(pixel[2]), bg_) << 8)
                        | mix(u32::from(pixel[3]), bb),
                );
            }
        }

        let stride = usize::from(draw_width) * 4;
        let max_rows = (60000 / stride).max(1);
        for (index, chunk) in out.chunks(max_rows * usize::from(draw_width)).enumerate() {
            let rows = (chunk.len() / usize::from(draw_width)) as u16;
            let bytes: Vec<u8> = chunk
                .iter()
                .flat_map(|pixel| {
                    if self.image_byte_order == ImageOrder::MSB_FIRST {
                        pixel.to_be_bytes()
                    } else {
                        pixel.to_le_bytes()
                    }
                })
                .collect();
            c.put_image(
                ImageFormat::Z_PIXMAP,
                self.back,
                gc,
                draw_width,
                rows,
                left as i16,
                (top as i16).saturating_add((index * max_rows) as i16),
                0,
                self.depth,
                &bytes,
            )?;
        }
        Ok(())
    }

    /// Put a finished `w` x `h` picture (`0xRRGGBB`, row by row) at
    /// (`x`, `y`) on the backing pixmap; the part outside it is cut off.
    #[allow(clippy::too_many_arguments)]
    pub fn rgb(
        &self,
        c: &RustConnection,
        gc: Gcontext,
        x: i16,
        y: i16,
        w: u16,
        h: u16,
        pixels: &[u32],
    ) -> Result<()> {
        let (w, h) = (usize::from(w), usize::from(h));
        if w == 0 || h == 0 || pixels.len() < w * h {
            return Ok(());
        }
        let left = i32::from(x).max(0);
        let top = i32::from(y).max(0);
        let right = (i32::from(x) + w as i32).min(i32::from(self.back_width));
        let bottom = (i32::from(y) + h as i32).min(i32::from(self.height));
        if right <= left || bottom <= top {
            return Ok(());
        }
        let cols = (right - left) as usize;
        let mut bytes = Vec::with_capacity(cols * (bottom - top) as usize * 4);
        for py in top..bottom {
            let row = (py - i32::from(y)) as usize * w;
            for px in left..right {
                let pixel = pixels[row + (px - i32::from(x)) as usize];
                bytes.extend_from_slice(&if self.image_byte_order == ImageOrder::MSB_FIRST {
                    pixel.to_be_bytes()
                } else {
                    pixel.to_le_bytes()
                });
            }
        }
        c.put_image(
            ImageFormat::Z_PIXMAP,
            self.back,
            gc,
            cols as u16,
            (bottom - top) as u16,
            left as i16,
            top as i16,
            0,
            self.depth,
            &bytes,
        )?;
        Ok(())
    }

    /// Copy the finished frame to the window in one request.
    ///
    /// A renderer created with `direct` has already drawn on the window.
    pub fn present(&self, c: &RustConnection, gc: Gcontext, win: Window, width: u16) -> Result<()> {
        if self.direct {
            return Ok(());
        }
        c.copy_area(
            self.back,
            win,
            gc,
            0,
            0,
            0,
            0,
            width.min(self.back_width),
            self.height,
        )?;
        Ok(())
    }

    /// Blend `ch` with its pen at `pen`, or with its ink centred in `centre`
    /// pixels from `pen`. The mask comes from the text's cache: each glyph is
    /// rasterised once.
    #[allow(clippy::too_many_arguments)]
    fn glyph(
        &self,
        c: &RustConnection,
        gc: Gcontext,
        ch: char,
        pen: i16,
        centre: Option<i16>,
        baseline: i16,
        fg: u32,
        bg: u32,
    ) -> Result<()> {
        let size = self.size;
        if let Some(r) = self.with_extra(ch, |t| {
            t.glyph(ch, size)
                .map(|g| (g.x, g.y, g.w, g.h, g.coverage.to_vec()))
        }) {
            let Some((x, y, w, h, coverage)) = r else {
                return Ok(());
            };
            let at = match centre {
                Some(span) => pen.saturating_add(((i32::from(span) - w) / 2 - x) as i16),
                None => pen,
            };
            let mask = Mask {
                width: w as u16,
                height: h as u16,
                x: x as i16,
                y: y as i16,
                coverage: &coverage,
            };
            return self.blend(c, gc, &mask, at, baseline, fg, bg);
        }
        let mut text = self.text.borrow_mut();
        let Some(g) = text.glyph(ch, self.size) else {
            return Ok(());
        };
        let at = match centre {
            Some(span) => pen.saturating_add(((i32::from(span) - g.w) / 2 - g.x) as i16),
            None => pen,
        };
        let mask = Mask {
            width: g.w as u16,
            height: g.h as u16,
            x: g.x as i16,
            y: g.y as i16,
            coverage: g.coverage,
        };
        self.blend(c, gc, &mask, at, baseline, fg, bg)
    }

    /// Upload one glyph, blended against the background colour, to the
    /// backing pixmap. Glyphs are always drawn over a known solid background
    /// (the tag cell or the bar), so no read-back is needed.
    #[allow(clippy::too_many_arguments)]
    fn blend(
        &self,
        c: &RustConnection,
        gc: Gcontext,
        mask: &Mask<'_>,
        pen: i16,
        baseline: i16,
        fg: u32,
        bg: u32,
    ) -> Result<()> {
        if mask.width == 0 || mask.height == 0 {
            return Ok(());
        }
        let gx = pen.saturating_add(mask.x);
        let gy = baseline.saturating_add(mask.y);
        // Reject glyphs entirely outside the bar.
        if gx >= i16::try_from(self.back_width).unwrap_or(0)
            || gy >= i16::try_from(self.height).unwrap_or(0)
        {
            return Ok(());
        }
        let (fr, fg_, fb) = split(fg);
        let (br, bg_, bb) = split(bg);
        let mut pixels = Vec::with_capacity(mask.coverage.len());
        for &a in mask.coverage {
            if a == 0 {
                pixels.push(bg);
                continue;
            }
            let a = u32::from(a);
            let mix = |f: u32, b: u32| ((f * a + b * (255 - a)) / 255) & 255;
            pixels.push((mix(fr, br) << 16) | (mix(fg_, bg_) << 8) | mix(fb, bb));
        }
        let stride = usize::from(mask.width) * 4;
        let max_rows = (60000 / stride).max(1);
        for (i, chunk) in pixels
            .chunks(max_rows * usize::from(mask.width))
            .enumerate()
        {
            let rows = (chunk.len() / usize::from(mask.width)) as u16;
            let bytes: Vec<u8> = chunk
                .iter()
                .flat_map(|p| {
                    if self.image_byte_order == ImageOrder::MSB_FIRST {
                        p.to_be_bytes()
                    } else {
                        p.to_le_bytes()
                    }
                })
                .collect();
            c.put_image(
                ImageFormat::Z_PIXMAP,
                self.back,
                gc,
                mask.width,
                rows,
                gx,
                gy.saturating_add((i * max_rows) as i16),
                0,
                self.depth,
                &bytes,
            )?;
        }
        Ok(())
    }
}

/// Coverage mask for one glyph, positioned relative to the pen origin.
struct Mask<'a> {
    width: u16,
    height: u16,
    /// Offset from the pen position (baseline at the glyph's own baseline).
    x: i16,
    y: i16,
    /// One coverage byte per pixel, row-major.
    coverage: &'a [u8],
}

/// True for an icon character: the Private Use Areas Nerd Fonts and Font
/// Awesome draw their glyphs in.
pub fn is_icon(ch: char) -> bool {
    matches!(u32::from(ch), 0xE000..=0xF8FF | 0xF0000..=0x10FFFD)
}

/// Two cells for an icon whose ink is more than a tenth wider than a cell.
fn wide_cells(ink: f32, advance: i16) -> i16 {
    let cell = f32::from(advance.max(1));
    if ink > cell * 1.1 {
        2
    } else {
        1
    }
}

fn split(colour: u32) -> (u32, u32, u32) {
    ((colour >> 16) & 255, (colour >> 8) & 255, colour & 255)
}

/// The icons-only fallback font: a Nerd Fonts symbols package or Font
/// Awesome. Loaded only when a character first needs it; a missing symbols
/// package just falls back to plain-text labels, so it never prevents the
/// bar from starting.
const SYMBOLS: &str =
    "Symbols Nerd Font Mono,Symbols Nerd Font,Font Awesome 6 Free,Font Awesome,FontAwesome";
const SYMBOL_FILES: &[&str] = &[
    "/usr/share/fonts/NerdFonts/ttf/symbols/SymbolsNerdFontMono-Regular.ttf",
    "/usr/share/fonts/NerdFonts/ttf/symbols/SymbolsNerdFont-Regular.ttf",
    "/usr/share/fonts/truetype/font-awesome/fontawesome-webfont.ttf",
    "/usr/share/fonts/font-awesome/fontawesome-webfont.ttf",
];

/// fontconfig, when it is installed, knows the system best. Nirufont Mono
/// is the suite's font (with its icons merged in); the fonts after it are
/// the fallback for a computer without it.
const MONO: &str =
    "Nirufont Mono,JetBrainsMono Nerd Font,JetBrains Mono,DejaVu Sans Mono:style=Regular";
/// The usual paths, across distributions. A machine with the bar and no
/// fontconfig still gets a bar.
const MONO_FILES: &[&str] = &[
    "/usr/share/fonts/TTF/DejaVuSansMono.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
    "/usr/share/fonts/dejavu/DejaVuSansMono.ttf",
    "/usr/share/fonts/liberation/LiberationMono-Regular.ttf",
    "/usr/share/fonts/TTF/LiberationMono-Regular.ttf",
    "/usr/share/fonts/liberation-mono/LiberationMono-Regular.ttf",
    "/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf",
    "/usr/share/fonts/noto/NotoSansMono-Regular.ttf",
];

/// Find a monospaced font, and say which ones were tried when none is there.
///
/// A bare `No such file or directory` from a missing font byte makes no sense
/// to anyone reading a log, and that is exactly what happened on a bare Arch
/// installation without fontconfig installed: the bar exited during start-up
/// and the session had no bar at all.
fn load_font(cfg: &Config) -> crate::Result<Text> {
    let text = match &cfg.font_path {
        Some(p) => {
            if let Err(e) = std::fs::File::open(p) {
                return Err(format!("font_path {p}: {e}").into());
            }
            Text::new(Some(p)).map_err(|_| "cannot read this file as a TrueType font")?
        }
        None => Text::matching(MONO, MONO_FILES).map_err(|e| {
            format!(
                "no monospaced font found ({e}). Install a font (for example ttf-dejavu, \
                 fonts-dejavu-core or dejavu-fonts-ttf) or set font_path in the config"
            )
        })?,
    };
    Ok(text.with_symbols(SYMBOLS, SYMBOL_FILES))
}

#[cfg(test)]
mod font_tests {
    use super::*;

    #[test]
    fn icons_come_from_a_nerd_font_mono_regular_first() {
        let list = "/usr/share/fonts/opentype/font-awesome/FontAwesome.otf\n\
                    /h/.local/share/fonts/JetBrainsMonoNLNerdFontMono-Thin.ttf\n\
                    /h/.local/share/fonts/JetBrainsMonoNerdFont-BoldItalic.ttf\n\
                    /h/.local/share/fonts/JetBrainsMonoNerdFontMono-Regular.ttf\n\
                    /h/.local/share/fonts/JetBrainsMonoNerdFontPropo-Regular.ttf\n";
        assert_eq!(
            best_font_file(list, '\u{f009}').as_deref(),
            Some("/h/.local/share/fonts/JetBrainsMonoNerdFontMono-Regular.ttf")
        );
        assert_eq!(best_font_file("", '\u{f009}'), None);
    }

    #[test]
    fn nirufont_icons_come_from_nirufont_first() {
        let list = "/h/.local/share/fonts/JetBrainsMonoNerdFontMono-Regular.ttf\n\
                    /usr/share/fonts/nirufont/NirufontSans-Regular.ttf\n\
                    /usr/share/fonts/nirufont/NirufontMono-Regular.ttf\n\
                    /usr/share/fonts/nirufont/NirufontMono-Bold.ttf\n";
        assert_eq!(
            best_font_file(list, nirukit::icons::BATTERY_60).as_deref(),
            Some("/usr/share/fonts/nirufont/NirufontMono-Regular.ttf")
        );
        // An old glyph keeps the Nerd Font.
        assert_eq!(
            best_font_file(list, '\u{f240}').as_deref(),
            Some("/h/.local/share/fonts/JetBrainsMonoNerdFontMono-Regular.ttf")
        );
    }

    #[test]
    fn a_missing_icon_falls_back_to_the_classic_glyph() {
        // Before any renderer exists every icon counts as drawable.
        assert_eq!(icon_or("\u{f0bd8}", "\u{f009}"), "\u{f0bd8}");
        assert_eq!(icon_or("", "\u{f009}"), "\u{f009}");
        assert_eq!(icon_or("", ""), "");
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_wide_icon_takes_two_cells() {
        assert_eq!(super::wide_cells(0.0, 10), 1);
        assert_eq!(super::wide_cells(9.0, 10), 1);
        assert_eq!(super::wide_cells(11.0, 10), 1);
        assert_eq!(super::wide_cells(11.5, 10), 2);
        assert_eq!(super::wide_cells(15.0, 10), 2);
    }

    #[test]
    fn split_extracts_channels() {
        let (r, g, b) = super::split(0x0f1a2b);
        assert_eq!((r, g, b), (0x0f, 0x1a, 0x2b));
    }
}
