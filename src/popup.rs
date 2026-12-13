//! Popups: a small panel under a clicked module.
//!
//! A popup is an override-redirect window, so the window manager does not tile
//! or focus it. Only one is open at a time, and it closes on:
//!
//!   * a click on the same module (toggle),
//!   * a click anywhere else, including the bar,
//!   * Escape, or
//!   * the configured timeout.
//!
//! The popup is a value the bar owns rather than a blocking call. The previous
//! version ran its own event loop, which stopped the bar from handling clicks
//! and let a second panel open on top of the first.
use crate::config::{Result, Theme};
use crate::render::Renderer;
use chrono::Local;
use std::time::{Duration, Instant};
use x11rb::{
    connection::Connection,
    protocol::{xproto::*, Event},
    rust_connection::RustConnection,
};

/// How an action row is drawn (see `crate::menu`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RowStyle {
    /// An ordinary row: chosen with the pointer or the arrow keys.
    #[default]
    Normal,
    /// A dimmed title over a group of rows; never chosen.
    Header,
    /// A thin line between groups, half a row high; never chosen.
    Separator,
}

/// One clickable row in an action menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActionRow {
    pub label: String,
    pub enabled: bool,
    pub separator: bool,
    pub header: bool,
}

/// Coloured dots under a span of a text line, such as a calendar day.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mark {
    /// Index into the panel's body lines.
    pub line: usize,
    /// First character column and width, in monospaced cells.
    pub col: usize,
    pub cols: usize,
    /// One small dot per colour, side by side.
    pub colours: Vec<u32>,
}

/// A coloured square drawn in one character cell, such as an event's calendar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bullet {
    pub line: usize,
    pub col: usize,
    pub colour: u32,
}

/// A click target that opens a URL in the browser.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub line: usize,
    pub col: usize,
    pub cols: usize,
    pub url: String,
}

/// Optional graphics and click targets on an informational panel.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Decor {
    pub marks: Vec<Mark>,
    pub bullets: Vec<Bullet>,
    pub links: Vec<Link>,
}

impl Decor {
    /// The link at a body line and character column.
    pub fn link_at(&self, line: usize, col: usize) -> Option<&str> {
        self.links
            .iter()
            .find(|l| l.line == line && col >= l.col && col < l.col + l.cols)
            .map(|l| l.url.as_str())
    }
}

/// A row the bar adds between a panel's status lines and its actions: a
/// slider, a live meter, a history graph, the graphs' range choice, or a
/// line of text that belongs with them.
#[derive(Clone, Debug, PartialEq)]
pub enum Widget {
    Slider(crate::slider::Slider),
    /// A live level, 0..=1 (the microphone's input), repainted while open.
    Meter {
        icon: String,
        label: String,
        level: f32,
    },
    Graph(crate::graph::Graph),
    /// The range choice of the panel's graphs: 1 h, 6 h, 24 h.
    Ranges,
    /// A line of dimmed text in the widget area (network totals).
    Note(String),
}

impl Widget {
    /// Height in rows of `lh` pixels, as pixels.
    fn height(&self, lh: i16) -> i16 {
        match self {
            Widget::Graph(_) => lh * 4 + lh / 2,
            _ => lh,
        }
    }

    fn live(&self) -> bool {
        matches!(self, Widget::Meter { .. })
    }
}

/// Where the rows of a panel are, in panel pixels (top, height).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Layout {
    pub widgets: Vec<(i16, i16)>,
    pub actions: Vec<(i16, i16)>,
    /// The footer's baseline.
    pub footer: i16,
    pub height: u16,
}

/// Lay a panel out: the title, the status lines, the widgets (after half a
/// row), the actions (after a gap), the footer.
pub fn layout(
    lh: i16,
    info_rows: usize,
    widgets: &[Widget],
    actions: &[ActionRow],
    extend: bool,
) -> Layout {
    let mut y = 10 + lh + lh * info_rows as i16;
    let mut out = Layout::default();
    if !widgets.is_empty() {
        if info_rows > 0 {
            y += lh / 2;
        }
        for w in widgets {
            let h = w.height(lh);
            out.widgets.push((y, h));
            y += h;
        }
    }
    if !actions.is_empty() {
        if !widgets.is_empty() {
            y += lh / 2;
        } else if info_rows > 0 {
            y += lh;
        }
        for a in actions {
            let h = if a.separator { lh / 2 } else { lh };
            out.actions.push((y, h));
            y += h;
        }
    }
    out.footer = y + lh;
    y += lh;
    if extend {
        y += lh;
    }
    out.height = (y + 4).max(1) as u16;
    out
}

/// The colours of an open panel.
#[derive(Clone, Copy, Debug)]
struct Colours {
    bg: u32,
    fg: u32,
    muted: u32,
    border: u32,
    accent: u32,
    alert: u32,
}

/// An open panel.
pub struct Popup {
    win: Window,
    /// Full-screen window under the panel that catches clicks anywhere else.
    catch: Window,
    gc: Gcontext,
    /// Module index the panel belongs to, so a second click toggles it.
    pub module: usize,
    opened: std::cell::Cell<Instant>,
    timeout: Duration,
    /// Where the panel is, so a click inside it does not close it.
    x: i16,
    y: i16,
    width: u16,
    height: u16,
    /// True when this module has a control view Return can open.
    controls: bool,
    title: String,
    lines: Vec<String>,
    /// Action rows for a menu. Empty for informational and control panels.
    actions: Vec<ActionRow>,
    /// Sliders, meters and graphs between the lines and the actions.
    widgets: std::cell::RefCell<Vec<Widget>>,
    rows: Layout,
    line_height: i16,
    font_size: f32,
    font_path: Option<String>,
    /// Focus owner before the panel took focus; restored when it closes.
    previous_focus: (Window, InputFocus),
    decor: Decor,
    /// Character advance of the panel font, known after the first paint.
    advance: std::cell::Cell<i16>,
    /// The action row under the pointer or chosen with the arrow keys.
    hovered: std::cell::Cell<Option<usize>>,
    /// The slider chosen with the arrow keys (a widget index).
    focused: std::cell::Cell<Option<usize>>,
    /// The slider the pointer is dragging.
    dragging: std::cell::Cell<Option<usize>>,
    /// The range the graphs show.
    range: std::cell::Cell<crate::graph::Range>,
    colours: Colours,
    /// Kept between paints: live rows repaint many times a second.
    renderer: std::cell::RefCell<Option<Renderer>>,
}

/// The left margin of panel text.
const LEFT: i16 = 14;

impl Popup {
    /// Draw a panel and return it.
    #[allow(clippy::too_many_arguments)]
    pub fn open(
        c: &RustConnection,
        root: Window,
        theme: &Theme,
        bar_height: u16,
        font_size: f32,
        font_path: Option<&str>,
        module: usize,
        bar_x: i16,
        bar_y: i16,
        bar_width: u16,
        open_above: bool,
        bar_window: Window,
        origin_x: i16,
        title: &str,
        lines: &[String],
        actions: &[ActionRow],
        controls: bool,
        timeout_seconds: u32,
        decor: &Decor,
        widgets: Vec<Widget>,
    ) -> Result<Self> {
        let line_height = (font_size * 1.5).ceil() as u16;
        let lh = i16::try_from(line_height).unwrap_or(i16::MAX);
        // As wide as the widest row needs (measured below, once the font is
        // loaded), at least MIN_WIDTH, at most the monitor.
        let max_width = max_panel_width(bar_width);
        let extend = actions.is_empty() && controls;
        let rows = layout(lh, lines.len(), &widgets, actions, extend);
        let height = rows.height;
        let x = panel_x(bar_x, bar_width, origin_x, max_width);
        let root_geometry = c.get_geometry(root)?.reply()?;
        let max_y = i32::from(root_geometry.height) - i32::from(height);
        let y = if open_above {
            (i32::from(bar_y) - i32::from(height)).max(0)
        } else {
            (i32::from(bar_y) + i32::from(bar_height)).min(max_y.max(0))
        } as i16;
        let previous_focus = c.get_input_focus()?.reply()?;

        let screen_width = c.setup().roots[0].width_in_pixels;
        let screen_height = c.setup().roots[0].height_in_pixels;
        let win = c.generate_id()?;
        let gc = c.generate_id()?;
        // A transparent, full-screen window below the panel. Any click that is
        // not on the panel lands here, which is how the panel learns that the
        // user clicked somewhere else. The window manager is untouched: this
        // window is override-redirect and private to the bar.
        let catch = c.generate_id()?;
        c.create_window(
            0,
            catch,
            root,
            0,
            0,
            screen_width,
            screen_height,
            0,
            WindowClass::INPUT_ONLY,
            0,
            &CreateWindowAux::new()
                .override_redirect(1)
                .event_mask(EventMask::BUTTON_PRESS),
        )?;
        c.map_window(catch)?;
        // The input-only catcher never paints, and the bar stays clickable above it.
        c.configure_window(
            bar_window,
            &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE),
        )?;
        let bg = Theme::pixel(&theme.background)?;
        c.create_window(
            0,
            win,
            root,
            x,
            y,
            max_width,
            height,
            0,
            WindowClass::INPUT_OUTPUT,
            0,
            &CreateWindowAux::new()
                .override_redirect(1)
                .background_pixel(bg)
                .border_pixel(Theme::pixel(&theme.border)?)
                .event_mask(
                    EventMask::EXPOSURE
                        | EventMask::BUTTON_PRESS
                        | EventMask::BUTTON_RELEASE
                        | EventMask::KEY_PRESS
                        | EventMask::POINTER_MOTION
                        | EventMask::LEAVE_WINDOW,
                ),
        )?;
        crate::set_wm_class(c, win)?;
        c.create_gc(gc, win, &CreateGCAux::new())?;
        // Measure, then size and place the window before it is mapped.
        let renderer = Renderer::direct(c, root, win, font_path, font_size, max_width, height)?;
        let (width, lines, actions) = fit(&renderer, title, lines, actions, max_width);
        let x = panel_x(bar_x, bar_width, origin_x, width);
        c.configure_window(
            win,
            &ConfigureWindowAux::new()
                .x(i32::from(x))
                .width(u32::from(width)),
        )?;
        // Grab the keyboard so Escape reaches the panel. The grab is released
        // when the window is destroyed.
        // Three layers, because no single one is reliable on every server:
        //   1. grab Escape and Return at the root, which works even when the
        //      focus is elsewhere,
        //   2. focus the panel, so a server that delivers keys by focus still
        //      reaches it,
        //   3. rely on the timeout, which needs nothing from X at all.
        // Plain Escape and Return, with no modifier. GrabMask::ANY fails when
        // the window manager already owns some combination of the key (NIRUWM
        // binds Super+Escape to lock the screen), so the bare key is grabbed
        // instead: it is free and it is the one a panel needs.
        for code in [9u8, 36u8] {
            let _ = c
                .grab_key(
                    true,
                    root,
                    ModMask::from(0u16),
                    code,
                    GrabMode::ASYNC,
                    GrabMode::ASYNC,
                )
                .ok()
                .and_then(|cookie| cookie.check().ok());
        }
        // Map before focusing: a focus request on an unmapped window is ignored.
        c.map_window(win)?;
        c.set_input_focus(InputFocus::PARENT, win, x11rb::CURRENT_TIME)?;
        c.flush()?;

        // The panel must be above the catch window.
        c.configure_window(win, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE))?;
        let interactive = !actions.is_empty()
            || widgets
                .iter()
                .any(|w| matches!(w, Widget::Slider(_) | Widget::Ranges));
        let popup = Self {
            win,
            catch,
            gc,
            module,
            opened: std::cell::Cell::new(Instant::now()),
            // A panel with things to choose waits at least 10 s, counted
            // from the last move or key in it.
            timeout: Duration::from_secs(u64::from(if !interactive || timeout_seconds == 0 {
                timeout_seconds
            } else {
                timeout_seconds.max(10)
            })),
            x,
            y,
            width,
            height,
            controls,
            title: title.to_string(),
            lines,
            actions,
            widgets: std::cell::RefCell::new(widgets),
            rows,
            line_height: lh,
            font_size,
            font_path: font_path.map(str::to_string),
            previous_focus: (previous_focus.focus, previous_focus.revert_to),
            decor: decor.clone(),
            advance: std::cell::Cell::new(0),
            hovered: std::cell::Cell::new(None),
            focused: std::cell::Cell::new(None),
            dragging: std::cell::Cell::new(None),
            range: std::cell::Cell::new(crate::graph::Range::default()),
            colours: Colours {
                bg,
                fg: Theme::pixel(&theme.foreground)?,
                muted: Theme::pixel(&theme.muted)?,
                border: Theme::pixel(&theme.border)?,
                accent: Theme::pixel(&theme.focus).unwrap_or(0x88_88_88),
                alert: crate::alert_pixel(bg),
            },
            renderer: std::cell::RefCell::new(Some(renderer)),
        };
        popup.paint(c, root)?;
        if crate::trace_hits_on() {
            eprintln!("{}", popup.trace());
        }
        Ok(popup)
    }

    /// Where the rows are, in root pixels, for the end-to-end tests:
    /// `nirubar: panel x,y,w,h widgets kind@top+h[:track_x+track_w]...
    /// actions top+h...`.
    fn trace(&self) -> String {
        let advance = self.advance.get().max(1);
        let mut line = format!(
            "nirubar: panel {},{},{},{} widgets",
            self.x, self.y, self.width, self.height
        );
        for (i, w) in self.widgets.borrow().iter().enumerate() {
            let (top, h) = self.rows.widgets[i];
            let kind = match w {
                Widget::Slider(_) => "slider",
                Widget::Meter { .. } => "meter",
                Widget::Graph(_) => "graph",
                Widget::Ranges => "ranges",
                Widget::Note(_) => "note",
            };
            line.push_str(&format!(" {kind}@{}+{h}", self.y + top));
            if let Widget::Slider(s) = w {
                let t = self.slider_track(s, advance);
                line.push_str(&format!(":{}+{}", self.x + t.x, t.width));
            }
        }
        line.push_str(" actions");
        for (top, h) in &self.rows.actions {
            line.push_str(&format!(" {}+{h}", self.y + top));
        }
        line
    }

    /// The panel's renderer, made on the first paint and kept.
    fn with_renderer<R>(
        &self,
        c: &RustConnection,
        root: Window,
        f: impl FnOnce(&mut Renderer) -> Result<R>,
    ) -> Result<R> {
        let mut slot = self.renderer.borrow_mut();
        if slot.is_none() {
            *slot = Some(Renderer::direct(
                c,
                root,
                self.win,
                self.font_path.as_deref(),
                self.font_size,
                self.width,
                self.height,
            )?);
        }
        let renderer = slot.as_mut().ok_or("no panel renderer")?;
        f(renderer)
    }

    fn paint(&self, c: &RustConnection, root: Window) -> Result<()> {
        self.with_renderer(c, root, |renderer| self.paint_with(c, renderer))?;
        c.flush()?;
        Ok(())
    }

    fn paint_with(&self, c: &RustConnection, renderer: &mut Renderer) -> Result<()> {
        let Colours { bg, fg, muted, .. } = self.colours;
        let font_size = self.font_size;
        let line_height = self.line_height;
        let lines = &self.lines;
        // The panel's renderer places text by baseline, so each line gets a row.
        let row = |i: i16| -> i16 { 10 + line_height * (i + 1) };
        let advance = renderer.width("M").max(1);
        self.advance.set(advance);
        renderer.line(c, self.gc, LEFT, row(0), &self.title.to_uppercase(), fg, bg)?;
        {
            // Lines with marks, bullets or links keep their cell columns.
            let plain = |i: usize| {
                !self.decor.marks.iter().any(|m| m.line == i)
                    && !self.decor.bullets.iter().any(|b| b.line == i)
                    && !self.decor.links.iter().any(|l| l.line == i)
            };
            let column = icon_column(
                lines
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| plain(*i))
                    .map(|(_, l)| l.as_str()),
                advance,
                |ch| renderer.icon_advance(ch),
            );
            for (i, line) in lines.iter().enumerate() {
                if line.is_empty() {
                    continue;
                }
                let baseline = row(i as i16 + 1);
                if plain(i) {
                    draw_row(renderer, c, self.gc, baseline, line, column, muted, bg)?;
                } else {
                    renderer.line(c, self.gc, LEFT, baseline, line, muted, bg)?;
                }
            }
            let cell_x = |col: usize| LEFT.saturating_add((col as i16).saturating_mul(advance));
            let dot = ((font_size / 4.0).round() as u16).clamp(3, 6);
            for mark in &self.decor.marks {
                let n = mark.colours.len() as i16;
                let span = (mark.cols as i16).saturating_mul(advance);
                let total = n * dot as i16 + (n - 1).max(0) * 2;
                let mut x = cell_x(mark.col) + (span - total) / 2;
                let y = row(mark.line as i16 + 1) + 2;
                for &colour in &mark.colours {
                    renderer.fill(
                        c,
                        self.gc,
                        Rectangle {
                            x,
                            y,
                            width: dot,
                            height: dot,
                        },
                        colour,
                    )?;
                    x += dot as i16 + 2;
                }
            }
            let square = ((font_size * 0.5).round() as u16).clamp(4, 12);
            for bullet in &self.decor.bullets {
                let x = cell_x(bullet.col) + (advance - square as i16) / 2;
                let y = row(bullet.line as i16 + 1)
                    - (font_size * 0.36).round() as i16
                    - square as i16 / 2;
                renderer.fill(
                    c,
                    self.gc,
                    Rectangle {
                        x,
                        y,
                        width: square,
                        height: square,
                    },
                    bullet.colour,
                )?;
            }
        }
        let count = self.widgets.borrow().len();
        for i in 0..count {
            self.paint_widget_with(c, renderer, i)?;
        }
        if !self.actions.is_empty() {
            // A leading icon gets a column as wide as the widest icon in the
            // menu, so a wide Font Awesome glyph never runs into its label.
            let column = icon_column(
                self.actions
                    .iter()
                    .filter(|a| !a.header)
                    .map(|a| a.label.as_str()),
                advance,
                |ch| renderer.icon_advance(ch),
            );
            for (i, action) in self.actions.iter().enumerate() {
                let (top, h) = self.rows.actions[i];
                if action.separator {
                    let y = top + h / 2;
                    renderer.fill(
                        c,
                        self.gc,
                        Rectangle {
                            x: LEFT,
                            y,
                            width: (self.width as i16 - 2 * LEFT).max(1) as u16,
                            height: 1,
                        },
                        self.colours.border,
                    )?;
                    continue;
                }
                if action.label.is_empty() {
                    continue;
                }
                let baseline = top + line_height;
                if action.header {
                    renderer.line(c, self.gc, LEFT, baseline, &action.label, muted, bg)?;
                    continue;
                }
                let colour = if action.enabled { fg } else { muted };
                draw_row(
                    renderer,
                    c,
                    self.gc,
                    baseline,
                    &action.label,
                    column,
                    colour,
                    bg,
                )?;
            }
            if let Some(h) = self.hovered.get() {
                self.bar_at(c, self.rows.actions[h].0, self.colours.accent)?;
            }
        }
        if let Some(f) = self.focused.get() {
            if let Some((top, _)) = self.rows.widgets.get(f) {
                self.bar_at(c, *top, self.colours.accent)?;
            }
        }
        let footer = self.footer_text();
        renderer.line(c, self.gc, LEFT, self.rows.footer, footer, muted, bg)?;
        Ok(())
    }

    fn footer_text(&self) -> &'static str {
        let widgets = self.widgets.borrow();
        let sliders = widgets.iter().any(|w| matches!(w, Widget::Slider(_)));
        let ranges = widgets.iter().any(|w| matches!(w, Widget::Ranges));
        if !self.actions.is_empty() && sliders {
            "Click, drag or scroll; ←/→ on a slider"
        } else if !self.actions.is_empty() {
            "Click, or Up/Down and Return"
        } else if sliders {
            "Drag or scroll; Up/Down, ←/→"
        } else if ranges && self.controls {
            "←/→: range    Return: open controls"
        } else if ranges {
            "←/→: 1 h, 6 h, 24 h    Esc: close"
        } else if self.controls {
            "Return: open controls    Esc: close"
        } else if !self.decor.links.is_empty() {
            "Click: open in browser    Esc: close"
        } else {
            "Informational panel    Esc: close"
        }
    }

    /// Repaint retained content after an Expose without losing the panel.
    pub fn repaint(&self, c: &RustConnection, root: Window, _theme: &Theme) -> Result<()> {
        self.paint(c, root)
    }

    /// Paint one widget row again (a moved slider, a new level).
    fn paint_widget(&self, c: &RustConnection, root: Window, i: usize) -> Result<()> {
        self.with_renderer(c, root, |r| self.paint_widget_with(c, r, i))?;
        c.flush()?;
        Ok(())
    }

    fn paint_widget_with(&self, c: &RustConnection, r: &mut Renderer, i: usize) -> Result<()> {
        let Some(&(top, h)) = self.rows.widgets.get(i) else {
            return Ok(());
        };
        let widgets = self.widgets.borrow();
        let Some(widget) = widgets.get(i) else {
            return Ok(());
        };
        let Colours {
            bg,
            fg,
            muted,
            border,
            accent,
            alert,
        } = self.colours;
        let lh = self.line_height;
        let width = self.width as i16;
        // Clear the row (not the focus bar at the far left).
        r.fill(
            c,
            self.gc,
            Rectangle {
                x: 10,
                y: top,
                width: (width - 10).max(1) as u16,
                height: h.max(1) as u16,
            },
            bg,
        )?;
        let advance = r.width("M").max(1);
        let baseline = top + lh;
        // The vertical middle of a text row.
        let mid = baseline - (self.font_size * 0.36).round() as i16;
        let lead = |r: &mut Renderer, icon: &str, label: &str, colour: u32| -> Result<i16> {
            let mut x = LEFT;
            if let Some(ch) = icon.chars().next() {
                let w = r.icon_advance(ch);
                r.icon_in(c, self.gc, x, w, baseline, ch, colour, bg)?;
                x += w + advance;
            }
            if !label.is_empty() {
                r.line(c, self.gc, x, baseline, label, colour, bg)?;
                x += r.width(label) + advance;
            }
            Ok(x)
        };
        match widget {
            Widget::Slider(s) => {
                let label_x = lead(r, &s.icon, &s.label, fg)?.max(self.slider_x(r, advance));
                let pct = format!("{:>3}%", s.value);
                let pct_w = r.width("100%");
                let track = crate::slider::track(label_x, width, pct_w, advance);
                let th = 4i16;
                let ty = mid - th / 2;
                let knob_x = track.x_of(s.value);
                r.fill(
                    c,
                    self.gc,
                    Rectangle {
                        x: track.x,
                        y: ty,
                        width: track.width.max(1) as u16,
                        height: th as u16,
                    },
                    border_or(border, muted, bg),
                )?;
                r.fill(
                    c,
                    self.gc,
                    Rectangle {
                        x: track.x,
                        y: ty,
                        width: (knob_x - track.x).max(0) as u16,
                        height: th as u16,
                    },
                    accent,
                )?;
                let kw = 6i16;
                let kh = (lh * 2 / 3).max(8);
                r.fill(
                    c,
                    self.gc,
                    Rectangle {
                        x: knob_x - kw / 2,
                        y: mid - kh / 2,
                        width: kw as u16,
                        height: kh as u16,
                    },
                    fg,
                )?;
                r.line(c, self.gc, width - LEFT - pct_w, baseline, &pct, fg, bg)?;
            }
            Widget::Meter { icon, label, level } => {
                let x0 = lead(r, icon, label, fg)?.max(LEFT + 3 * advance);
                let right = width - LEFT;
                let segments = 24i16;
                let span = (right - x0).max(segments * 2);
                let lit = (level.clamp(0.0, 1.0) * f32::from(segments)).round() as i16;
                let sh = (lh / 3).max(4);
                for k in 0..segments {
                    let sx = x0 + span * k / segments;
                    let ex = x0 + span * (k + 1) / segments;
                    let colour = if k >= lit {
                        border_or(border, muted, bg)
                    } else if k >= segments * 5 / 6 {
                        alert
                    } else {
                        accent
                    };
                    r.fill(
                        c,
                        self.gc,
                        Rectangle {
                            x: sx,
                            y: mid - sh / 2,
                            width: (ex - sx - 2).max(1) as u16,
                            height: sh as u16,
                        },
                        colour,
                    )?;
                }
            }
            Widget::Note(text) => {
                draw_row(r, c, self.gc, baseline, text, advance, muted, bg)?;
            }
            Widget::Ranges => {
                let current = self.range.get();
                let mut x = LEFT;
                for range in crate::graph::Range::ALL.iter() {
                    let label = range.label();
                    let w = r.width(label) + 2 * advance;
                    let on = *range == current;
                    if on {
                        r.fill(
                            c,
                            self.gc,
                            Rectangle {
                                x,
                                y: mid - lh / 3,
                                width: w as u16,
                                height: (lh * 2 / 3) as u16,
                            },
                            accent,
                        )?;
                    }
                    let (colour, ground) = if on { (bg, accent) } else { (muted, bg) };
                    r.line(c, self.gc, x + advance, baseline, label, colour, ground)?;
                    x += w + advance;
                }
            }
            Widget::Graph(g) => {
                self.paint_graph(c, r, g, top, h)?;
            }
        }
        Ok(())
    }

    fn paint_graph(
        &self,
        c: &RustConnection,
        r: &mut Renderer,
        g: &crate::graph::Graph,
        top: i16,
        h: i16,
    ) -> Result<()> {
        use crate::graph::{self as gr, Role, Shape};
        let Colours {
            bg,
            fg,
            muted,
            border,
            accent,
            ..
        } = self.colours;
        let lh = self.line_height;
        let width = self.width as i16;
        let range = self.range.get();
        let minutes = range.minutes();
        let n = gr::buckets(range, g.fold);
        let folded: Vec<Vec<Option<f32>>> = g
            .series
            .iter()
            .map(|s| gr::fold(&s.minutes, minutes, n, g.fold))
            .collect();
        // Title and the numbers of the first series.
        r.line(c, self.gc, LEFT, top + lh, &g.title, fg, bg)?;
        let summary = match g
            .series
            .first()
            .and_then(|s| gr::stats(&s.minutes, minutes))
        {
            Some((min, max, now)) if g.fold == gr::Fold::Average => format!(
                "min {}  max {}  now {}",
                gr::format(g.unit, min),
                gr::format(g.unit, max),
                gr::format(g.unit, now)
            ),
            Some(_) => {
                let total = |i: usize| {
                    folded
                        .get(i)
                        .map(|v| v.iter().flatten().sum::<f32>())
                        .unwrap_or(0.0)
                };
                format!(
                    "↓ {}  ↑ {}",
                    gr::format(g.unit, total(0)),
                    gr::format(g.unit, total(1))
                )
            }
            None => "no samples yet".into(),
        };
        let sw = r.width(&summary);
        r.line(c, self.gc, width - LEFT - sw, top + lh, &summary, muted, bg)?;
        let plot_top = top + lh + lh / 3;
        let plot_h = h - lh - lh / 3 - lh - lh / 6;
        let plot_w = width - 2 * LEFT;
        let max = gr::scale_max(g.fixed_max, &folded);
        let grid = border_or(border, muted, bg);
        // A dotted line at the top of the scale, a solid one at its foot.
        let mut x = LEFT;
        while x < LEFT + plot_w {
            r.fill(
                c,
                self.gc,
                Rectangle {
                    x,
                    y: plot_top,
                    width: 2,
                    height: 1,
                },
                grid,
            )?;
            x += 6;
        }
        let base = match g.shape {
            Shape::Bars => plot_top + plot_h,
            Shape::Mirror => plot_top + plot_h / 2,
        };
        let reach = match g.shape {
            Shape::Bars => plot_h,
            Shape::Mirror => plot_h / 2,
        };
        r.fill(
            c,
            self.gc,
            Rectangle {
                x: LEFT,
                y: base,
                width: plot_w as u16,
                height: 1,
            },
            grid,
        )?;
        let bucket_x = |i: usize| LEFT + (plot_w as i32 * i as i32 / n as i32) as i16;
        for (si, series) in folded.iter().enumerate() {
            let role = g.series.get(si).map(|s| s.role).unwrap_or(Role::Primary);
            for (i, v) in series.iter().enumerate() {
                let Some(v) = v else { continue };
                let x0 = bucket_x(i);
                let x1 = bucket_x(i + 1);
                let bw = (x1 - x0 - i16::from(x1 - x0 >= 3)).max(1);
                let bh = gr::bar_height(*v, max, reach);
                if bh == 0 {
                    continue;
                }
                let rect = match (g.shape, role) {
                    (Shape::Bars, Role::Primary) => Rectangle {
                        x: x0,
                        y: base - bh,
                        width: bw as u16,
                        height: bh as u16,
                    },
                    // A short mark at the value's height.
                    (Shape::Bars, Role::Secondary) => Rectangle {
                        x: x0,
                        y: (base - bh).clamp(plot_top, base - 2),
                        width: bw as u16,
                        height: 2,
                    },
                    (Shape::Mirror, Role::Primary) => Rectangle {
                        x: x0,
                        y: base - bh,
                        width: bw as u16,
                        height: bh as u16,
                    },
                    (Shape::Mirror, Role::Secondary) => Rectangle {
                        x: x0,
                        y: base + 1,
                        width: bw as u16,
                        height: bh as u16,
                    },
                };
                let colour = match role {
                    Role::Primary => accent,
                    Role::Secondary => fg,
                };
                r.fill(c, self.gc, rect, colour)?;
            }
        }
        // The times under the plot.
        let axis_y = top + h - lh / 6;
        let [left, middle, right] = gr::axis(range);
        r.line(c, self.gc, LEFT, axis_y, left, muted, bg)?;
        let mw = r.width(middle);
        r.line(
            c,
            self.gc,
            LEFT + (plot_w - mw) / 2,
            axis_y,
            middle,
            muted,
            bg,
        )?;
        let rw = r.width(right);
        r.line(c, self.gc, width - LEFT - rw, axis_y, right, muted, bg)?;
        Ok(())
    }

    /// The thin accent bar left of a row at panel y `top` (or the ground
    /// to erase it).
    fn bar_at(&self, c: &RustConnection, top: i16, colour: u32) -> Result<()> {
        let lh = self.line_height.max(1);
        c.change_gc(self.gc, &ChangeGCAux::new().foreground(colour))?;
        c.poly_fill_rectangle(
            self.win,
            self.gc,
            &[Rectangle {
                x: 5,
                y: top + lh / 4,
                width: 4,
                height: (lh * 3 / 4).max(2) as u16,
            }],
        )?;
        Ok(())
    }

    fn action_usable(&self, i: usize) -> bool {
        self.actions
            .get(i)
            .is_some_and(|a| a.enabled && !a.separator && !a.header && !a.label.is_empty())
    }

    fn slider_indices(&self) -> Vec<usize> {
        self.widgets
            .borrow()
            .iter()
            .enumerate()
            .filter(|(_, w)| matches!(w, Widget::Slider(_)))
            .map(|(i, _)| i)
            .collect()
    }

    /// Mark an action row as the chosen one (pointer or arrow keys).
    pub fn hover(&self, c: &RustConnection, index: Option<usize>) -> Result<()> {
        self.opened.set(Instant::now());
        let index = index.filter(|i| self.action_usable(*i));
        let old = self.hovered.get();
        if old == index {
            return Ok(());
        }
        if let Some(o) = old {
            self.bar_at(c, self.rows.actions[o].0, self.colours.bg)?;
        }
        if let Some(n) = index {
            self.bar_at(c, self.rows.actions[n].0, self.colours.accent)?;
            self.focus_slider(c, None)?;
        }
        self.hovered.set(index);
        c.flush()?;
        Ok(())
    }

    fn focus_slider(&self, c: &RustConnection, index: Option<usize>) -> Result<()> {
        let old = self.focused.get();
        if old == index {
            return Ok(());
        }
        if let Some(o) = old.and_then(|o| self.rows.widgets.get(o)) {
            self.bar_at(c, o.0, self.colours.bg)?;
        }
        if let Some(n) = index.and_then(|n| self.rows.widgets.get(n)) {
            self.bar_at(c, n.0, self.colours.accent)?;
        }
        self.focused.set(index);
        Ok(())
    }

    /// The action row at a root y, if the pointer is over one.
    fn action_at(&self, root_y: i16) -> Option<usize> {
        let rel = root_y - self.y;
        self.rows
            .actions
            .iter()
            .position(|(top, h)| rel >= *top && rel < top + h)
    }

    /// The widget row at a root y.
    fn widget_at(&self, root_y: i16) -> Option<usize> {
        let rel = root_y - self.y;
        self.rows
            .widgets
            .iter()
            .position(|(top, h)| rel >= *top && rel < top + h)
    }

    /// Move the focus up or down through the sliders and then the usable
    /// actions, round the end.
    pub fn step(&self, c: &RustConnection, delta: i32) -> Result<()> {
        self.opened.set(Instant::now());
        #[derive(Clone, Copy, PartialEq)]
        enum Item {
            Slider(usize),
            Action(usize),
        }
        let mut items: Vec<Item> = self
            .slider_indices()
            .into_iter()
            .map(Item::Slider)
            .collect();
        items.extend(
            (0..self.actions.len())
                .filter(|i| self.action_usable(*i))
                .map(Item::Action),
        );
        if items.is_empty() {
            return Ok(());
        }
        let current = match (self.focused.get(), self.hovered.get()) {
            (Some(s), _) => items.iter().position(|i| *i == Item::Slider(s)),
            (_, Some(a)) => items.iter().position(|i| *i == Item::Action(a)),
            _ => None,
        };
        let n = items.len() as i32;
        let next = match current {
            Some(p) => (p as i32 + delta).rem_euclid(n),
            None if delta > 0 => 0,
            None => n - 1,
        };
        match items[next as usize] {
            Item::Slider(s) => {
                self.hover(c, None)?;
                self.focus_slider(c, Some(s))?;
            }
            Item::Action(a) => self.hover(c, Some(a))?,
        }
        c.flush()?;
        Ok(())
    }

    /// The slider under a drag or a click at a root position, and the value
    /// that position stands for.
    fn slider_value_at(&self, index: usize, root_x: i16) -> Option<u32> {
        let advance = self.advance.get().max(1);
        let widgets = self.widgets.borrow();
        let Widget::Slider(s) = widgets.get(index)? else {
            return None;
        };
        let track = self.slider_track(s, advance);
        Some(track.value_at(root_x - self.x))
    }

    /// Where every slider's track starts: after the widest icon and label,
    /// so that the tracks of one panel line up.
    fn slider_x(&self, r: &Renderer, advance: i16) -> i16 {
        let widgets = self.widgets.borrow();
        widgets
            .iter()
            .filter_map(|w| match w {
                Widget::Slider(s) => Some(s),
                _ => None,
            })
            .map(|s| {
                let mut x = LEFT;
                if let Some(ch) = s.icon.chars().next() {
                    x += r.icon_advance(ch) + advance;
                }
                if !s.label.is_empty() {
                    x += r.width(&s.label) + advance;
                }
                x
            })
            .fold(LEFT + 3 * advance, i16::max)
    }

    fn slider_track(&self, _s: &crate::slider::Slider, advance: i16) -> crate::slider::Track {
        // The same arithmetic as the paint.
        let renderer = self.renderer.borrow();
        let x = renderer
            .as_ref()
            .map_or(LEFT + 3 * advance, |r| self.slider_x(r, advance));
        let pct_w = renderer
            .as_ref()
            .map(|r| r.width("100%"))
            .unwrap_or(advance * 4);
        crate::slider::track(x, self.width as i16, pct_w, advance)
    }

    /// Show a new value on a slider (repainting only its row). Returns the
    /// slider when the value changed.
    pub fn set_slider(
        &self,
        c: &RustConnection,
        root: Window,
        index: usize,
        value: u32,
    ) -> Result<Option<crate::slider::Slider>> {
        self.opened.set(Instant::now());
        let changed = {
            let mut widgets = self.widgets.borrow_mut();
            match widgets.get_mut(index) {
                Some(Widget::Slider(s)) if s.value != value.min(100) => {
                    s.value = value.min(100);
                    Some(s.clone())
                }
                _ => None,
            }
        };
        if changed.is_some() {
            self.paint_widget(c, root, index)?;
        }
        Ok(changed)
    }

    /// A slider's value from its source while nobody moves it (a hotkey
    /// changed the volume): repainted only when it differs.
    pub fn follow_slider(
        &self,
        c: &RustConnection,
        root: Window,
        index: usize,
        value: u32,
    ) -> Result<()> {
        if self.dragging.get() == Some(index) {
            return Ok(());
        }
        let changed = {
            let mut widgets = self.widgets.borrow_mut();
            match widgets.get_mut(index) {
                Some(Widget::Slider(s)) if s.value != value.min(100) => {
                    s.value = value.min(100);
                    true
                }
                _ => false,
            }
        };
        if changed {
            self.paint_widget(c, root, index)?;
        }
        Ok(())
    }

    /// The sliders, by widget index.
    pub fn sliders(&self) -> Vec<(usize, crate::slider::Slider)> {
        self.widgets
            .borrow()
            .iter()
            .enumerate()
            .filter_map(|(i, w)| match w {
                Widget::Slider(s) => Some((i, s.clone())),
                _ => None,
            })
            .collect()
    }

    /// The slider at a widget index.
    pub fn slider(&self, index: usize) -> Option<crate::slider::Slider> {
        match self.widgets.borrow().get(index) {
            Some(Widget::Slider(s)) => Some(s.clone()),
            _ => None,
        }
    }

    /// True when a row repaints by itself while the panel is open.
    /// Someone is using the panel: a row chosen with the keyboard or a
    /// slider held. It is not drawn again under them.
    pub fn busy(&self) -> bool {
        self.focused.get().is_some() || self.dragging.get().is_some()
    }

    pub fn live(&self) -> bool {
        self.widgets.borrow().iter().any(Widget::live)
    }

    /// A new level for the live meters; repainted when it moved visibly.
    pub fn set_level(&self, c: &RustConnection, root: Window, level: f32) -> Result<()> {
        let mut dirty = Vec::new();
        for (i, w) in self.widgets.borrow_mut().iter_mut().enumerate() {
            if let Widget::Meter { level: l, .. } = w {
                if (*l - level).abs() >= 1.0 / 48.0 {
                    *l = level;
                    dirty.push(i);
                }
            }
        }
        for i in dirty {
            self.paint_widget(c, root, i)?;
        }
        Ok(())
    }

    /// Show another range in every graph of the panel.
    pub fn set_range(
        &self,
        c: &RustConnection,
        root: Window,
        range: crate::graph::Range,
    ) -> Result<()> {
        self.opened.set(Instant::now());
        if self.range.get() == range {
            return Ok(());
        }
        self.range.set(range);
        let n = self.widgets.borrow().len();
        for i in 0..n {
            let repaint = matches!(
                self.widgets.borrow().get(i),
                Some(Widget::Graph(_) | Widget::Ranges)
            );
            if repaint {
                self.paint_widget(c, root, i)?;
            }
        }
        Ok(())
    }

    fn has_ranges(&self) -> bool {
        self.widgets
            .borrow()
            .iter()
            .any(|w| matches!(w, Widget::Ranges))
    }

    /// The range under a click on the range row.
    fn range_at(&self, root_x: i16) -> Option<crate::graph::Range> {
        let advance = self.advance.get().max(1);
        let renderer = self.renderer.borrow();
        let mut x = self.x + LEFT;
        for range in crate::graph::Range::ALL {
            let w = renderer
                .as_ref()
                .map(|r| r.width(range.label()))
                .unwrap_or(advance * range.label().chars().count() as i16)
                + 2 * advance;
            if root_x >= x && root_x < x + w {
                return Some(range);
            }
            x += w + advance;
        }
        None
    }

    /// True when a pointer position is inside the panel.
    fn contains(&self, x: i16, y: i16) -> bool {
        x >= self.x
            && x < self.x + self.width as i16
            && y >= self.y
            && y < self.y + self.height as i16
    }

    /// The link under a root position, if any. Body line `i` has its
    /// baseline at `10 + line_height * (i + 2)`; a row reaches from most of a
    /// line above the baseline to a little below it.
    fn link_at(&self, root_x: i16, root_y: i16) -> Option<&str> {
        let lh = i32::from(self.line_height.max(1));
        let rel_y = i32::from(root_y) - i32::from(self.y);
        let t = rel_y - 10 + lh * 4 / 5;
        let line = t.div_euclid(lh) - 2;
        let rel_x = i32::from(root_x) - i32::from(self.x) - 14;
        let advance = i32::from(self.advance.get().max(1));
        if line < 0 || rel_x < 0 {
            return None;
        }
        self.decor
            .link_at(line as usize, (rel_x / advance) as usize)
    }

    /// Expire the panel after the configured time. Never while a slider is
    /// held.
    pub fn expired(&self) -> bool {
        self.dragging.get().is_none()
            && !self.timeout.is_zero()
            && self.opened.get().elapsed() >= self.timeout
    }

    pub fn window(&self) -> Window {
        self.win
    }

    pub fn catch_window(&self) -> Window {
        self.catch
    }

    pub fn destroy(&self, c: &RustConnection, root: Window) -> Result<()> {
        c.ungrab_key(0, root, ModMask::from(0u16))?;
        c.destroy_window(self.win)?;
        c.destroy_window(self.catch)?;
        c.free_gc(self.gc)?;
        let (window, revert) = self.previous_focus;
        if window > 1 {
            let _ = c.set_input_focus(revert, window, x11rb::CURRENT_TIME);
        }
        c.flush()?;
        Ok(())
    }
}

/// The track colour: the theme's border, or its dimmed text colour when the
/// border is the background itself (a borderless theme).
fn border_or(border: u32, muted: u32, bg: u32) -> u32 {
    if border == bg {
        muted
    } else {
        border
    }
}

/// Reaction to an event while a panel is open.
pub enum Outcome {
    /// Keep the panel.
    Keep,
    /// Close the panel and do nothing else.
    Close,
    /// Close the panel and open this module's explicit control view.
    Controls,
    /// Close the panel and invoke this action row.
    Action(usize),
    /// Close the panel and open this URL in the browser.
    Open(String),
    /// The pointer moved over this action row (or off all of them).
    Hover(Option<usize>),
    /// The arrow keys moved the chosen action.
    Step(i32),
    /// A slider (widget index) moved to this value.
    Slider(usize, u32),
    /// The pointer let go of a slider: send its last value now.
    SliderDone(usize),
    /// Show the graphs over another range.
    Range(crate::graph::Range),
}

impl Popup {
    /// Decide what an event means for this panel.
    pub fn handle(&self, event: &Event) -> Outcome {
        match event {
            // A click on the catch window is by definition outside the panel.
            Event::ButtonPress(e) if e.event == self.catch => Outcome::Close,
            Event::ButtonPress(e) => {
                if self.contains(e.root_x, e.root_y) {
                    self.opened.set(Instant::now());
                    if let Some(w) = self.widget_at(e.root_y) {
                        let is_slider = self.slider(w).is_some();
                        if is_slider {
                            let current = self.slider(w).map(|s| s.value).unwrap_or(0);
                            return match e.detail {
                                1 => {
                                    self.dragging.set(Some(w));
                                    match self.slider_value_at(w, e.root_x) {
                                        Some(v) => Outcome::Slider(w, v),
                                        None => Outcome::Keep,
                                    }
                                }
                                4 => Outcome::Slider(
                                    w,
                                    (current as i32 + crate::slider::WHEEL_STEP).clamp(0, 100)
                                        as u32,
                                ),
                                5 => Outcome::Slider(
                                    w,
                                    (current as i32 - crate::slider::WHEEL_STEP).clamp(0, 100)
                                        as u32,
                                ),
                                _ => Outcome::Keep,
                            };
                        }
                        let ranges = matches!(self.widgets.borrow().get(w), Some(Widget::Ranges));
                        if ranges && e.detail == 1 {
                            return match self.range_at(e.root_x) {
                                Some(r) => Outcome::Range(r),
                                None => Outcome::Keep,
                            };
                        }
                        if self.has_ranges() && matches!(e.detail, 4 | 5) {
                            return Outcome::Range(self.range.get().step(if e.detail == 4 {
                                -1
                            } else {
                                1
                            }));
                        }
                        return Outcome::Keep;
                    }
                    if !self.actions.is_empty() && e.detail == 1 {
                        if let Some(index) = self.action_at(e.root_y) {
                            if self.action_usable(index) {
                                return Outcome::Action(index);
                            }
                            return Outcome::Keep;
                        }
                    }
                    if e.detail == 1 && !self.decor.links.is_empty() {
                        if let Some(url) = self.link_at(e.root_x, e.root_y) {
                            return Outcome::Open(url.to_string());
                        }
                    }
                    if self.controls && e.detail == 1 && self.action_at(e.root_y).is_none() {
                        return Outcome::Controls;
                    }
                    return Outcome::Keep;
                }
                // A click on the bar at the module that opened it toggles it,
                // and a click elsewhere on the bar passes through so modules
                // stay responsive.
                Outcome::Close
            }
            Event::ButtonRelease(e) if e.detail == 1 => match self.dragging.take() {
                Some(w) => Outcome::SliderDone(w),
                None => Outcome::Keep,
            },
            Event::MotionNotify(_) if self.dragging.get().is_some() => {
                let Event::MotionNotify(e) = event else {
                    return Outcome::Keep;
                };
                let w = self.dragging.get().unwrap_or(0);
                match self.slider_value_at(w, e.root_x) {
                    Some(v) => Outcome::Slider(w, v),
                    None => Outcome::Keep,
                }
            }
            Event::MotionNotify(e) if !self.actions.is_empty() => {
                Outcome::Hover(self.action_at(e.root_y))
            }
            Event::LeaveNotify(_) if !self.actions.is_empty() => Outcome::Hover(None),
            // Up and Down choose a slider or an action.
            Event::KeyPress(e) if e.detail == 111 && self.focusable() => Outcome::Step(-1),
            Event::KeyPress(e) if e.detail == 116 && self.focusable() => Outcome::Step(1),
            // Left and Right move a focused slider, else the graphs' range.
            Event::KeyPress(e) if matches!(e.detail, 113 | 114) => {
                let delta = if e.detail == 113 { -1 } else { 1 };
                if let Some(s) = self
                    .focused
                    .get()
                    .and_then(|f| self.slider(f).map(|s| (f, s)))
                {
                    return Outcome::Slider(s.0, s.1.stepped(delta * crate::slider::KEY_STEP));
                }
                if self.has_ranges() {
                    return Outcome::Range(self.range.get().step(delta));
                }
                // A panel with sliders only: the first one.
                if let Some((i, s)) = self.sliders().into_iter().next() {
                    return Outcome::Slider(i, s.stepped(delta * crate::slider::KEY_STEP));
                }
                Outcome::Keep
            }
            // Return runs the chosen action, or opens the explicit controls.
            Event::KeyPress(e) if e.detail == 36 => match self.hovered.get() {
                Some(i) => Outcome::Action(i),
                None if self.controls => Outcome::Controls,
                None if self.focusable() => Outcome::Keep,
                None => Outcome::Close,
            },
            Event::KeyPress(_) => Outcome::Close,
            _ => Outcome::Keep,
        }
    }

    fn focusable(&self) -> bool {
        !self.actions.is_empty() || !self.slider_indices().is_empty()
    }
}

/// Calendar for the current month, Monday first, English short weekdays.
#[cfg(test)]
pub fn calendar(date_format: &str) -> (String, Vec<String>) {
    use chrono::Datelike;
    let now = Local::now();
    calendar_for(now.year(), now.month(), date_format)
}

/// Calendar for an explicit month; the bar lets the user step through months.
pub fn calendar_for(year: i32, month: u32, date_format: &str) -> (String, Vec<String>) {
    let now = Local::now();
    let title = format!("{} {:04}", month_name(month), year);
    let mut lines = vec![format!("today: {}", now.format(date_format))];
    lines.push(String::new());
    lines.push("Wk  Mon Tue Wed Thu Fri Sat Sun".to_string());
    lines.extend(crate::module::month_grid(year, month));
    lines.push(String::new());
    lines.push("←/→ change month".to_string());
    (title, lines)
}

fn month_name(m: u32) -> &'static str {
    const NAMES: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    NAMES.get(m as usize - 1).copied().unwrap_or("")
}

/// The narrowest panel.
pub const MIN_WIDTH: u16 = 340;
/// Space kept between a panel and the monitor's edges.
const EDGE: u16 = 8;

/// The widest a panel may be on a monitor `monitor` pixels wide.
pub fn max_panel_width(monitor: u16) -> u16 {
    monitor.saturating_sub(2 * EDGE).max(MIN_WIDTH)
}

/// The panel's width for rows that need `needed` pixels (margins included).
pub fn panel_width(needed: i32, max_width: u16) -> u16 {
    needed.clamp(i32::from(MIN_WIDTH), i32::from(max_width.max(MIN_WIDTH))) as u16
}

/// The panel's root x: under the module, kept inside the bar's monitor.
pub fn panel_x(bar_x: i16, bar_width: u16, origin_x: i16, width: u16) -> i16 {
    let low = i32::from(bar_x);
    let high = (low + i32::from(bar_width) - i32::from(width)).max(low);
    (low + i32::from(origin_x)).clamp(low, high) as i16
}

/// `text` cut with "…" so that `right(text)` stays within `limit`.
pub fn ellipsize(text: &str, limit: i16, right: impl Fn(&str) -> i16) -> String {
    if right(text) <= limit {
        return text.to_string();
    }
    let mut chars: Vec<char> = text.chars().collect();
    while !chars.is_empty() {
        chars.pop();
        let cut: String = chars.iter().collect::<String>().trim_end().to_string() + "…";
        if right(&cut) <= limit {
            return cut;
        }
    }
    "…".to_string()
}

/// Where a row drawn by `draw_row` ends.
fn row_right(renderer: &Renderer, text: &str, advance: i16, column: i16) -> i16 {
    match split_icon(text) {
        Some(parts) => {
            let (_, label_x) = icon_row_x(LEFT, &parts, advance, column);
            label_x.saturating_add(renderer.width(parts.label))
        }
        None => continuation_x(LEFT, text, advance, column).saturating_add(renderer.width(text)),
    }
}

/// The panel's width from its widest row, and the lines and rows with
/// "…" where even the widest panel is not enough.
fn fit(
    renderer: &Renderer,
    title: &str,
    lines: &[String],
    actions: &[ActionRow],
    max_width: u16,
) -> (u16, Vec<String>, Vec<ActionRow>) {
    let advance = renderer.width("M").max(1);
    let icons = |rows: &mut dyn Iterator<Item = &str>| {
        icon_column(rows, advance, |ch| renderer.icon_advance(ch))
    };
    let line_column = icons(&mut lines.iter().map(String::as_str));
    let action_column = icons(
        &mut actions
            .iter()
            .filter(|a| !a.header)
            .map(|a| a.label.as_str()),
    );
    let widest = lines
        .iter()
        .map(|l| row_right(renderer, l, advance, line_column))
        .chain(
            actions
                .iter()
                .map(|a| row_right(renderer, &a.label, advance, action_column)),
        )
        .chain([LEFT.saturating_add(renderer.width(&title.to_uppercase()))])
        .max()
        .unwrap_or(0);
    let width = panel_width(i32::from(widest) + i32::from(LEFT), max_width);
    let limit = width as i16 - LEFT;
    let lines = lines
        .iter()
        .map(|l| ellipsize(l, limit, |t| row_right(renderer, t, advance, line_column)))
        .collect();
    let actions = actions
        .iter()
        .map(|a| ActionRow {
            label: ellipsize(&a.label, limit, |t| {
                row_right(renderer, t, advance, action_column)
            }),
            ..a.clone()
        })
        .collect();
    (width, lines, actions)
}

/// Draw one panel row at the panel's left margin: a leading icon centred in
/// the icon column and its label after the column (see [`split_icon`]), an
/// indented row moved along with the labels, any other row as it is.
#[allow(clippy::too_many_arguments)]
fn draw_row(
    renderer: &mut Renderer,
    c: &RustConnection,
    gc: Gcontext,
    baseline: i16,
    text: &str,
    column: i16,
    colour: u32,
    background: u32,
) -> Result<()> {
    const LEFT: i16 = 14;
    let advance = renderer.width("M").max(1);
    let Some(parts) = split_icon(text) else {
        let x = continuation_x(LEFT, text, advance, column);
        return renderer.line(c, gc, x, baseline, text, colour, background);
    };
    let (icon_x, label_x) = icon_row_x(LEFT, &parts, advance, column);
    renderer.line(c, gc, LEFT, baseline, parts.prefix, colour, background)?;
    renderer.icon_in(
        c, gc, icon_x, column, baseline, parts.icon, colour, background,
    )?;
    renderer.line(c, gc, label_x, baseline, parts.label, colour, background)
}

/// An action row with a leading icon: the text before it (the chosen
/// marker), the icon, and the label after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IconRow<'a> {
    pub prefix: &'a str,
    pub icon: char,
    pub label: &'a str,
}

/// Split a row whose icon is among its first three characters and stands
/// alone (a space or nothing after it), such as `● <icon> Tile  [Super+T]`.
pub fn split_icon(row: &str) -> Option<IconRow<'_>> {
    let (at, icon) = row
        .char_indices()
        .take(3)
        .find(|(_, ch)| crate::render::is_icon(*ch))?;
    let rest = &row[at + icon.len_utf8()..];
    if !(rest.is_empty() || rest.starts_with(' ')) {
        return None;
    }
    Some(IconRow {
        prefix: &row[..at],
        icon,
        label: rest.strip_prefix(' ').unwrap_or(rest),
    })
}

/// Width of a menu's icon column: the widest measured advance of the
/// icons its rows start with, never less than one cell.
pub fn icon_column<'a>(
    rows: impl IntoIterator<Item = &'a str>,
    advance: i16,
    mut measure: impl FnMut(char) -> i16,
) -> i16 {
    rows.into_iter()
        .filter_map(split_icon)
        .map(|r| measure(r.icon))
        .fold(advance.max(1), i16::max)
}

/// Where a row's icon and label start: the icon after its prefix cells,
/// the label one cell after the icon column (the space the text had).
pub fn icon_row_x(x: i16, row: &IconRow<'_>, advance: i16, column: i16) -> (i16, i16) {
    let cells = row.prefix.chars().count() as i16;
    let icon_x = x.saturating_add(cells.saturating_mul(advance));
    (
        icon_x,
        icon_x.saturating_add(column).saturating_add(advance),
    )
}

/// Where an indented row without an icon starts, such as a mode's
/// `      Focus for 25 min`: its indent counted from where the labels began
/// when an icon took one cell, so it stays under its mode's label when a
/// wide icon moves the labels right.
pub fn continuation_x(x: i16, text: &str, advance: i16, column: i16) -> i16 {
    if text.starts_with(' ') {
        x.saturating_add(column.saturating_sub(advance).max(0))
    } else {
        x
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Datelike;

    #[test]
    fn panel_width_fits_the_widest_row_inside_the_monitor() {
        // At least the old 340 px, at most the monitor less its margins.
        assert_eq!(max_panel_width(1280), 1264);
        assert_eq!(max_panel_width(200), MIN_WIDTH);
        assert_eq!(panel_width(120, 1264), MIN_WIDTH);
        assert_eq!(panel_width(512, 1264), 512);
        assert_eq!(panel_width(5000, 1264), 1264);
        // Under the module, but never past the monitor's right edge.
        assert_eq!(panel_x(0, 1280, 100, 512), 100);
        assert_eq!(panel_x(0, 1280, 1200, 512), 768);
        assert_eq!(panel_x(1920, 2560, 2400, 600), 1920 + 1960);
        assert_eq!(panel_x(0, 300, 50, 340), 0);
        // "…" only when the text does not fit.
        let right = |t: &str| t.chars().count() as i16 * 10;
        assert_eq!(ellipsize("short", 100, right), "short");
        assert_eq!(ellipsize("a long line of text", 100, right), "a long li…");
        assert_eq!(ellipsize("abc", 5, right), "…");
    }

    #[test]
    fn a_leading_icon_splits_from_its_marker_and_label() {
        let row = split_icon("● \u{f009} Tile    [Super+T]").expect("icon row");
        assert_eq!(row.prefix, "● ");
        assert_eq!(row.icon, '\u{f009}');
        assert_eq!(row.label, "Tile    [Super+T]");
        assert!(split_icon("● Back to normal").is_none());
        assert!(split_icon("      Focus for 25 min").is_none());
        // An icon glued to text is not a column icon.
        assert!(split_icon("\u{f009}x tile").is_none());
        assert_eq!(split_icon("\u{f009}").map(|r| r.label), Some(""));
    }

    #[test]
    fn labels_never_overlap_the_widest_icon() {
        // A cell of 9 px, Font Awesome glyphs measured 9..15 px wide (the
        // desktop and the grid are the wide ones), one narrow icon.
        let advance = 9;
        let measured = |ch: char| match ch {
            '\u{f108}' => 15,
            '\u{f009}' => 13,
            '\u{f017}' => 11,
            _ => 9,
        };
        let rows = [
            "○ \u{f017} Focus  Quiet",
            "● \u{f108} Present  Sharing [manual]",
            "○ \u{f009} Tile",
            "      Focus for 25 min",
            "○ \u{f025} Studio",
            "○ Back to normal",
        ];
        let column = icon_column(rows, advance, measured);
        assert_eq!(column, 15);
        let mut label_xs = Vec::new();
        for text in rows {
            let Some(row) = split_icon(text) else {
                continue;
            };
            let (icon_x, label_x) = icon_row_x(14, &row, advance, column);
            assert!(label_x >= icon_x + measured(row.icon) + advance, "{text}");
            label_xs.push(label_x);
        }
        // Labels line up whatever the icon.
        assert!(label_xs.windows(2).all(|w| w[0] == w[1]), "{label_xs:?}");
        // A mode's minute rows stay two cells in from its label, as they
        // were with one-cell icons ("○ X " is four cells, the indent six).
        let minutes = "      Focus for 25 min";
        assert_eq!(
            continuation_x(14, minutes, advance, column) + 6 * advance,
            label_xs[0] + 2 * advance
        );
        assert_eq!(continuation_x(14, "○ Back to normal", advance, column), 14);
        // A menu of narrow icons keeps the old spacing: icon, space, label.
        let narrow = icon_column(["○ \u{f025} Studio"], advance, |_| 7);
        assert_eq!(narrow, advance);
        let row = split_icon("○ \u{f025} Studio").unwrap();
        assert_eq!(icon_row_x(14, &row, advance, narrow), (32, 50));
    }

    fn row(label: &str, separator: bool, header: bool) -> ActionRow {
        ActionRow {
            label: label.into(),
            enabled: true,
            separator,
            header,
        }
    }

    #[test]
    fn widgets_sit_between_the_lines_and_the_actions() {
        let lh = 23;
        // The old panel: lines, a gap row, actions, footer.
        let old = layout(
            lh,
            2,
            &[],
            &[row("a", false, false), row("b", false, false)],
            false,
        );
        assert_eq!(old.actions, [(10 + lh * 4, lh), (10 + lh * 5, lh)]);
        assert_eq!(old.height, (lh * 7 + 14) as u16);
        // An informational panel with a control view keeps its extra row.
        let info = layout(lh, 3, &[], &[], true);
        assert_eq!(info.height, (lh * 6 + 14) as u16);
        assert_eq!(info.footer, 10 + lh * 5);
        // Sliders and a graph after half a row; a separator is half a row.
        let slider = Widget::Slider(crate::slider::Slider::new(
            crate::slider::Kind::Volume,
            "",
            "",
            40,
        ));
        let graph = Widget::Graph(crate::graph::Graph {
            title: "CPU".into(),
            unit: crate::graph::Unit::Percent,
            fold: crate::graph::Fold::Average,
            shape: crate::graph::Shape::Bars,
            fixed_max: Some(100.0),
            series: Vec::new(),
        });
        let l = layout(
            lh,
            1,
            &[slider, Widget::Ranges, graph],
            &[
                row("x", false, false),
                row("", true, false),
                row("More", false, false),
            ],
            false,
        );
        let first = 10 + lh * 2 + lh / 2;
        assert_eq!(l.widgets[0], (first, lh));
        assert_eq!(l.widgets[1], (first + lh, lh));
        assert_eq!(l.widgets[2], (first + 2 * lh, lh * 4 + lh / 2));
        let actions = first + 2 * lh + lh * 4 + lh / 2 + lh / 2;
        assert_eq!(l.actions[0], (actions, lh));
        assert_eq!(l.actions[1], (actions + lh, lh / 2));
        assert_eq!(l.actions[2], (actions + lh + lh / 2, lh));
        // Rows never overlap.
        let mut all: Vec<(i16, i16)> = l.widgets.iter().chain(&l.actions).copied().collect();
        all.sort();
        assert!(all.windows(2).all(|w| w[0].0 + w[0].1 <= w[1].0));
        assert!(l.footer - lh >= all.last().map(|r| r.0 + r.1).unwrap());
    }

    #[test]
    fn calendar_title_has_a_month_name() {
        let (title, lines) = calendar("%Y-%m-%d");
        assert!(title.contains(&Local::now().year().to_string()));
        assert!(lines.iter().any(|l| l.starts_with("Wk  Mon")));
    }

    #[test]
    fn every_month_has_a_name() {
        for m in 1..=12 {
            assert!(!month_name(m).is_empty());
        }
    }
}
