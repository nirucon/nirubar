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
    /// Root y where the first action row starts.
    action_top: i16,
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
    /// The accent colour of the hover bar, and the background to erase it.
    accent: u32,
    background: u32,
}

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
    ) -> Result<Self> {
        let line_height = (font_size * 1.5).ceil() as u16;
        let width: u16 = 340;
        // Information lines, then (after a gap) the actions, then the footer.
        let gap = u16::from(!lines.is_empty() && !actions.is_empty());
        let info_rows = if actions.is_empty() || !lines.is_empty() {
            lines.len() as u16
        } else {
            0
        };
        let content_rows = info_rows + gap + actions.len() as u16;
        let extend = if actions.is_empty() {
            u16::from(controls)
        } else {
            0
        };
        let height = line_height * (content_rows + 2 + extend) + 14;
        // Root coordinates, clamped inside the bar's physical monitor.
        let max_x = i32::from(bar_x) + i32::from(bar_width) - i32::from(width);
        let x = (i32::from(bar_x) + i32::from(origin_x))
            .clamp(i32::from(bar_x), max_x.max(i32::from(bar_x))) as i16;
        let root_geometry = c.get_geometry(root)?.reply()?;
        let max_y = i32::from(root_geometry.height) - i32::from(height);
        let y = if open_above {
            (i32::from(bar_y) - i32::from(height)).max(0)
        } else {
            (i32::from(bar_y) + i32::from(bar_height)).min(max_y.max(0))
        } as i16;
        let action_top = y
            .saturating_add(10)
            .saturating_add(i16::try_from(line_height * (1 + info_rows + gap)).unwrap_or(i16::MAX));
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
            width,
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
                        | EventMask::KEY_PRESS
                        | EventMask::POINTER_MOTION
                        | EventMask::LEAVE_WINDOW,
                ),
        )?;
        crate::set_wm_class(c, win)?;
        c.create_gc(gc, win, &CreateGCAux::new())?;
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
        let popup = Self {
            win,
            catch,
            gc,
            module,
            opened: std::cell::Cell::new(Instant::now()),
            // A panel with things to choose waits at least 10 s, counted
            // from the last move or key in it.
            timeout: Duration::from_secs(u64::from(
                if actions.is_empty() || timeout_seconds == 0 {
                    timeout_seconds
                } else {
                    timeout_seconds.max(10)
                },
            )),
            x,
            y,
            width,
            height,
            controls,
            title: title.to_string(),
            lines: lines.to_vec(),
            actions: actions.to_vec(),
            action_top,
            line_height: i16::try_from(line_height).unwrap_or(i16::MAX),
            font_size,
            font_path: font_path.map(str::to_string),
            previous_focus: (previous_focus.focus, previous_focus.revert_to),
            decor: decor.clone(),
            advance: std::cell::Cell::new(0),
            hovered: std::cell::Cell::new(None),
            accent: Theme::pixel(&theme.focus).unwrap_or(0x88_88_88),
            background: bg,
        };
        popup.paint(c, root, theme, font_size, font_path, title, lines)?;
        Ok(popup)
    }

    #[allow(clippy::too_many_arguments)]
    fn paint(
        &self,
        c: &RustConnection,
        root: Window,
        theme: &Theme,
        font_size: f32,
        font_path: Option<&str>,
        title: &str,
        lines: &[String],
    ) -> Result<()> {
        let bg = Theme::pixel(&theme.background)?;
        let fg = Theme::pixel(&theme.foreground)?;
        let muted = Theme::pixel(&theme.muted)?;
        let line_height = (font_size * 1.5).ceil() as i16;
        let mut renderer = Renderer::direct(
            c,
            root,
            self.win,
            font_path,
            font_size,
            self.width,
            self.height,
        )?;
        // The panel's renderer places text by baseline, so each line gets a row.
        let row = |i: i16| -> i16 { 10 + line_height * (i + 1) };
        let advance = renderer.width("M").max(1);
        self.advance.set(advance);
        renderer.line(c, self.gc, 14, row(0), &title.to_uppercase(), fg, bg)?;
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
                    draw_row(&mut renderer, c, self.gc, baseline, line, column, muted, bg)?;
                } else {
                    renderer.line(c, self.gc, 14, baseline, line, muted, bg)?;
                }
            }
            let cell_x = |col: usize| 14i16.saturating_add((col as i16).saturating_mul(advance));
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
            if self.actions.is_empty() {
                let footer = if self.controls {
                    "Return: open controls    Esc: close"
                } else if !self.decor.links.is_empty() {
                    "Click: open in browser    Esc: close"
                } else {
                    "Informational panel    Esc: close"
                };
                renderer.line(
                    c,
                    self.gc,
                    14,
                    row(lines.len() as i16 + 1),
                    footer,
                    muted,
                    bg,
                )?;
            }
        }
        if !self.actions.is_empty() {
            let first = self.first_action_row(lines.len());
            // A leading icon gets a column as wide as the widest icon in the
            // menu, so a wide Font Awesome glyph never runs into its label.
            let column = icon_column(
                self.actions.iter().map(|a| a.label.as_str()),
                advance,
                |ch| renderer.icon_advance(ch),
            );
            for (i, action) in self.actions.iter().enumerate() {
                if action.separator || action.label.is_empty() {
                    continue;
                }
                let colour = if action.enabled { fg } else { muted };
                let baseline = row(first + i as i16);
                draw_row(
                    &mut renderer,
                    c,
                    self.gc,
                    baseline,
                    &action.label,
                    column,
                    colour,
                    bg,
                )?;
            }
            renderer.line(
                c,
                self.gc,
                14,
                row(first + self.actions.len() as i16),
                "Click, or Up/Down and Return",
                muted,
                bg,
            )?;
            if let Some(h) = self.hovered.get() {
                self.bar(c, h, self.accent)?;
            }
        }
        c.flush()?;
        Ok(())
    }

    /// Repaint retained content after an Expose without losing the panel.
    pub fn repaint(&self, c: &RustConnection, root: Window, theme: &Theme) -> Result<()> {
        self.paint(
            c,
            root,
            theme,
            self.font_size,
            self.font_path.as_deref(),
            &self.title,
            &self.lines,
        )
    }

    /// The body row of the first action: after the information lines and a
    /// gap row when there are both.
    fn first_action_row(&self, lines: usize) -> i16 {
        if lines == 0 {
            1
        } else {
            lines as i16 + 2
        }
    }

    /// The thin accent bar left of an action row (or the ground to erase it).
    fn bar(&self, c: &RustConnection, index: usize, colour: u32) -> Result<()> {
        let lh = self.line_height.max(1);
        let top = self.action_top - self.y + lh * index as i16 + lh / 4;
        c.change_gc(self.gc, &ChangeGCAux::new().foreground(colour))?;
        c.poly_fill_rectangle(
            self.win,
            self.gc,
            &[Rectangle {
                x: 5,
                y: top,
                width: 4,
                height: (lh * 3 / 4).max(2) as u16,
            }],
        )?;
        Ok(())
    }

    /// Mark an action row as the chosen one (pointer or arrow keys).
    pub fn hover(&self, c: &RustConnection, index: Option<usize>) -> Result<()> {
        self.opened.set(Instant::now());
        let index = index.filter(|i| {
            self.actions
                .get(*i)
                .is_some_and(|a| a.enabled && !a.separator && !a.label.is_empty())
        });
        let old = self.hovered.get();
        if old == index {
            return Ok(());
        }
        if let Some(o) = old {
            self.bar(c, o, self.background)?;
        }
        if let Some(n) = index {
            self.bar(c, n, self.accent)?;
        }
        self.hovered.set(index);
        c.flush()?;
        Ok(())
    }

    /// The action row at a root y, if the pointer is over one.
    fn action_at(&self, root_y: i16) -> Option<usize> {
        if self.actions.is_empty() || root_y < self.action_top {
            return None;
        }
        let i = ((root_y - self.action_top) / self.line_height.max(1)) as usize;
        (i < self.actions.len()).then_some(i)
    }

    /// Move the chosen action up or down, skipping rows that do nothing.
    pub fn step(&self, c: &RustConnection, delta: i32) -> Result<()> {
        let n = self.actions.len() as i32;
        if n == 0 {
            return Ok(());
        }
        let usable = |i: i32| {
            self.actions
                .get(i as usize)
                .is_some_and(|a| a.enabled && !a.separator && !a.label.is_empty())
        };
        let mut i = match self.hovered.get() {
            Some(h) => h as i32,
            None if delta > 0 => -1,
            None => n,
        };
        for _ in 0..n {
            i = (i + delta).rem_euclid(n);
            if usable(i) {
                return self.hover(c, Some(i as usize));
            }
        }
        Ok(())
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

    /// Expire the panel after the configured time.
    pub fn expired(&self) -> bool {
        !self.timeout.is_zero() && self.opened.get().elapsed() >= self.timeout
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
}

impl Popup {
    /// Decide what an event means for this panel.
    pub fn handle(&self, event: &Event) -> Outcome {
        match event {
            // A click on the catch window is by definition outside the panel.
            Event::ButtonPress(e) if e.event == self.catch => Outcome::Close,
            Event::ButtonPress(e) => {
                // The bottom line is an action, not explanatory content.
                if self.contains(e.root_x, e.root_y) {
                    if !self.actions.is_empty() && e.detail == 1 && e.root_y >= self.action_top {
                        let row = (e.root_y - self.action_top) / self.line_height.max(1);
                        let index = row.max(0) as usize;
                        if let Some(action) = self.actions.get(index) {
                            if action.enabled && !action.separator {
                                return Outcome::Action(index);
                            }
                        }
                        return Outcome::Keep;
                    }
                    if e.detail == 1 && !self.decor.links.is_empty() {
                        if let Some(url) = self.link_at(e.root_x, e.root_y) {
                            return Outcome::Open(url.to_string());
                        }
                    }
                    if self.controls && e.detail == 1 {
                        return Outcome::Controls;
                    }
                    return Outcome::Keep;
                }
                // A click on the bar at the module that opened it toggles it,
                // and a click elsewhere on the bar passes through so modules
                // stay responsive.
                Outcome::Close
            }
            Event::MotionNotify(e) if !self.actions.is_empty() => {
                Outcome::Hover(self.action_at(e.root_y))
            }
            Event::LeaveNotify(_) if !self.actions.is_empty() => Outcome::Hover(None),
            // Up and Down choose an action.
            Event::KeyPress(e) if !self.actions.is_empty() && e.detail == 111 => Outcome::Step(-1),
            Event::KeyPress(e) if !self.actions.is_empty() && e.detail == 116 => Outcome::Step(1),
            // Return runs the chosen action, or opens the explicit controls.
            Event::KeyPress(e) if e.detail == 36 => match self.hovered.get() {
                Some(i) => Outcome::Action(i),
                None if self.controls => Outcome::Controls,
                None if !self.actions.is_empty() => Outcome::Keep,
                None => Outcome::Close,
            },
            Event::KeyPress(_) => Outcome::Close,
            _ => Outcome::Keep,
        }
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
