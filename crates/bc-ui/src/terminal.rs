//! The user's terminal below the conversation (PNL-02): one shell for a
//! folder, kept while the panel is hidden and while other chats are open. The
//! shell and its grid are behind `bc_engine::terminal`; here is the drawing,
//! the keyboard and the mouse.
use crate::{
    Workspace,
    files::EdgeDrag,
    theme::{Palette, palette},
};
use bc_engine::{
    EngineHandle, Terminal, Workdir,
    terminal::{
        Color, Colors, Cursor, CursorShape, Screen, Scroll, Select, Size as GridSize, Spot, Status,
        Style, pasted,
    },
};
use bc_i18n::ui as t;
use gpui_kit::assets::IconName as Glyph;
use gpui_kit::base::{InteractiveElementExt as _, ResizeHandleState};
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Copy, Paste, SelectAll},
    menu::ContextMenuExt as _,
    resizable::resize_handle,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::{collections::HashMap, ops::Range, path::PathBuf, rc::Rc, sync::Arc, time::Duration};

mod keys;

const CONTEXT: &str = "Terminal";
/// The height before the user changes it, the least, and what stays above.
const HEIGHT: f32 = 260.;
const MIN_HEIGHT: f32 = 120.;
const ABOVE: f32 = 330.;
const GRAB: f32 = 10.;
const PADDING: f32 = 8.;

pub(crate) fn install(cx: &mut App) {
    cx.bind_keys(bindings());
}

fn bindings() -> Vec<KeyBinding> {
    // GPUI Kit moves the focus with these everywhere in the window, and then
    // the key never gets to `key`, so no shell could complete a word.
    let mut keys: Vec<_> = ["tab", "shift-tab"]
        .map(|key| KeyBinding::new(key, NoAction {}, Some(CONTEXT)))
        .into();
    if cfg!(target_os = "macos") {
        keys.push(KeyBinding::new("cmd-c", Copy, Some(CONTEXT)));
        keys.push(KeyBinding::new("cmd-v", Paste, Some(CONTEXT)));
        keys.push(KeyBinding::new("cmd-a", SelectAll, Some(CONTEXT)));
    } else {
        keys.push(KeyBinding::new("ctrl-shift-c", Copy, Some(CONTEXT)));
        keys.push(KeyBinding::new("ctrl-shift-v", Paste, Some(CONTEXT)));
        if cfg!(windows) {
            keys.push(KeyBinding::new("ctrl-v", Paste, Some(CONTEXT)));
        }
        // GPUI Kit copies with it everywhere in the window, and then the key
        // never gets to `key`, which interrupts the program.
        keys.push(KeyBinding::new("ctrl-c", NoAction {}, Some(CONTEXT)));
        // The programs in the terminal need these more than the window does.
        for key in ["ctrl-n", "ctrl-o", "ctrl-f", "ctrl-k", "ctrl-s"] {
            keys.push(KeyBinding::new(key, NoAction {}, Some(CONTEXT)));
        }
    }
    keys
}

/// The terminals of the window, by folder.
pub(crate) struct Dock {
    open: bool,
    height: f32,
    edge: EdgeDrag,
    shells: HashMap<PathBuf, Entity<TerminalPanel>>,
}

impl Default for Dock {
    fn default() -> Self {
        Self {
            open: false,
            height: HEIGHT,
            edge: EdgeDrag::default(),
            shells: HashMap::new(),
        }
    }
}

/// What is dragged: the upper edge of the panel.
#[derive(Clone)]
pub(crate) struct Edge;

impl Render for Edge {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

fn fit(wanted: f32, window: f32) -> f32 {
    wanted.clamp(MIN_HEIGHT, (window - ABOVE).max(MIN_HEIGHT))
}

impl Workspace {
    pub(crate) fn terminal_open(&self) -> bool {
        self.terminal.open
    }

    /// Shows the terminal of the active chat's folder, or hides it. Hidden, it
    /// goes on running.
    pub(crate) fn toggle_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings_open {
            return;
        }
        if !self.terminal.open && self.untrusted().is_some() {
            return self.with_trust(window, cx, Self::toggle_terminal);
        }
        self.terminal.open = !self.terminal.open;
        if self.terminal.open {
            if let Some(panel) = self.terminal_panel(cx) {
                panel.read(cx).focus.clone().focus(window, cx);
            }
        } else {
            self.input.update(cx, |s, cx| s.focus(window, cx));
        }
        cx.notify();
    }

    pub(crate) fn drag_terminal(&mut self, y: Pixels, window: &Window, cx: &mut Context<Self>) {
        let (from, height) = self.terminal.edge.taken;
        let wanted = height + from - f32::from(y);
        self.terminal.height = fit(wanted, window.viewport_size().height.into());
        cx.notify();
    }

    /// How many terminals run a program. Asks the system, so not while drawing.
    pub(crate) fn busy_terminals(&self, cx: &App) -> usize {
        let shells = self.terminal.shells.values();
        shells
            .filter_map(|panel| panel.read(cx).running())
            .filter(|terminal| terminal.busy())
            .count()
    }

    /// Its next picture starts a new shell.
    pub(crate) fn forget_terminal(&mut self, folder: &PathBuf) {
        self.terminal.shells.remove(folder);
    }

    /// Ends the shells in folders no chat uses any more.
    pub(crate) fn drop_terminals(&mut self) {
        let mut shells = std::mem::take(&mut self.terminal.shells);
        shells.retain(|folder, _| {
            let mut used = self.chats.iter().filter_map(|chat| self.chat_folder(chat));
            used.any(|one| one == *folder)
        });
        self.terminal.shells = shells;
    }

    pub(crate) fn terminal_panel(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<Entity<TerminalPanel>> {
        let place = self.chats[self.active].workdir();
        let folder = self.engine.folder(&place).ok()?;
        if let Some(known) = self.terminal.shells.get(&folder) {
            return Some(known.clone());
        }
        let engine = self.engine.clone();
        let panel = cx.new(|cx| TerminalPanel::new(engine, place, folder.clone(), cx));
        let key = folder.clone();
        let window = self.window;
        cx.subscribe(&panel, move |this, _, event: &Leave, cx| {
            if *event == Leave::Close {
                this.terminal.shells.remove(&key);
            }
            this.terminal.open = false;
            cx.notify();
            let input = this.input.clone();
            cx.defer(move |cx| {
                let _ = window.update(cx, |_, window, cx| {
                    input.update(cx, |s, cx| s.focus(window, cx));
                });
            });
        })
        .detach();
        self.terminal.shells.insert(folder, panel.clone());
        Some(panel)
    }

    /// The panel with the edge that changes its height.
    pub(crate) fn terminal_dock(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.terminal.open || self.settings_open {
            return None;
        }
        let panel = self.terminal_panel(cx)?;
        let height = fit(self.terminal.height, window.viewport_size().height.into());
        let accent = palette(cx).accent;
        let mut edge = resize_handle::<Edge, Edge>("terminal-edge", Axis::Vertical)
            .with_appearance(Rc::new(move |handle, _, _| {
                let held = handle.state() != ResizeHandleState::Idle;
                let line = div().w_full().h(px(2.)).flex_shrink_0();
                Some(line.when(held, |s| s.bg(accent)).into_any_element())
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, _| {
                    this.terminal.edge.taken = (event.position.y.into(), height);
                }),
            )
            .on_drag(Edge, |edge, _, _, cx| cx.new(|_| edge.clone()))
            .on_double_click(cx.listener(|this, _, _, cx| {
                this.terminal.height = HEIGHT;
                cx.notify();
            }));
        edge.interactivity().base_style.min_size.height = Some(px(GRAB).into());
        Some(
            div()
                .relative()
                .w_full()
                .h(px(height))
                .flex_shrink_0()
                .child(panel)
                .child(edge)
                .into_any_element(),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Leave {
    Hide,
    /// The shell goes, too.
    Close,
}

impl EventEmitter<Leave> for TerminalPanel {}

enum Shell {
    /// Starts when the size of the panel is known.
    Waiting,
    Starting,
    Running(Arc<dyn Terminal>),
    Failed(String),
}

pub(crate) struct TerminalPanel {
    engine: EngineHandle,
    place: Workdir,
    folder: PathBuf,
    focus: FocusHandle,
    shell: Shell,
    status: Status,
    /// Of the last frame: where the cells begin, and how big one is.
    origin: Point<Pixels>,
    cell: Size<Pixels>,
    size: Option<GridSize>,
    /// What the input method has not finished yet.
    composing: String,
    cursor: Option<Cursor>,
    selecting: bool,
    /// A part of a line the wheel has moved.
    wheel: f32,
    work: Option<Task<()>>,
}

impl TerminalPanel {
    fn new(engine: EngineHandle, place: Workdir, folder: PathBuf, cx: &mut Context<Self>) -> Self {
        Self {
            engine,
            place,
            folder,
            focus: cx.focus_handle(),
            shell: Shell::Waiting,
            status: Status::default(),
            origin: Point::default(),
            cell: Size::default(),
            size: None,
            composing: String::new(),
            cursor: None,
            selecting: false,
            wheel: 0.,
            work: None,
        }
    }

    fn running(&self) -> Option<&Arc<dyn Terminal>> {
        match &self.shell {
            Shell::Running(terminal) => Some(terminal),
            _ => None,
        }
    }

    fn start(&mut self, size: GridSize, cx: &mut Context<Self>) {
        self.shell = Shell::Starting;
        self.status = Status::default();
        let opening = self.engine.open_terminal(self.place.clone(), size);
        self.work = Some(cx.spawn(async move |this, cx| {
            let opened = opening.await;
            let mut status = match opened {
                Ok(terminal) => {
                    let status = terminal.status();
                    let known = this.update(cx, |this, cx| {
                        this.shell = Shell::Running(terminal);
                        cx.notify();
                    });
                    if known.is_err() {
                        return;
                    }
                    status
                }
                Err(error) => {
                    let _ = this.update(cx, |this, cx| {
                        this.shell = Shell::Failed(format!("{error:#}"));
                        cx.notify();
                    });
                    return;
                }
            };
            loop {
                let now = status.borrow_and_update().clone();
                let left = this.update(cx, |this, cx| {
                    let left = now.ended.is_some_and(|ended| ended.code == Some(0));
                    this.status = now;
                    cx.notify();
                    if left {
                        cx.emit(Leave::Close);
                    }
                    left
                });
                // Much output at once is drawn once a frame.
                cx.background_executor()
                    .timer(Duration::from_millis(8))
                    .await;
                if !matches!(left, Ok(false)) || status.changed().await.is_err() {
                    return;
                }
            }
        }));
    }

    fn again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.shell = Shell::Waiting;
        self.work = None;
        self.focus.clone().focus(window, cx);
        cx.notify();
    }

    /// Something typed: it goes to the end of the history.
    fn write(&mut self, bytes: Vec<u8>, cx: &mut Context<Self>) {
        if let Some(terminal) = self.running() {
            terminal.scroll(Scroll::Bottom);
            terminal.select(Select::Nothing);
            terminal.write(bytes);
            cx.notify();
        }
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(terminal) = self.running().cloned() else {
            return;
        };
        let key = &event.keystroke;
        let m = key.modifiers;
        let modes = terminal.screen().modes;
        // Without a selection it interrupts.
        if cfg!(windows) && key.key == "c" && m.control && !m.shift && !m.alt {
            let selected = terminal.selected();
            if selected.is_some() {
                cx.stop_propagation();
                terminal.select(Select::Nothing);
                return self.copied(selected, cx);
            }
        }
        if m.shift && !modes.whole_screen && matches!(key.key.as_str(), "pageup" | "pagedown") {
            let page = self.size.map_or(1, |size| i32::from(size.rows));
            let up = key.key == "pageup";
            terminal.scroll(Scroll::Lines(if up { page } else { -page }));
            cx.stop_propagation();
            return cx.notify();
        }
        let typed = key.key_char.clone().filter(|text| {
            event.is_held && !(m.control || m.platform) && !text.chars().any(char::is_control)
        });
        // The system offers accents for a letter held down; here it repeats.
        let Some(bytes) = keys::bytes(key, modes).or(typed.map(String::into_bytes)) else {
            return;
        };
        cx.stop_propagation();
        window.prevent_default();
        self.write(bytes, cx);
    }

    fn copied(&self, text: Option<String>, cx: &mut Context<Self>) {
        if let Some(text) = text {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
        cx.notify();
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        self.copied(self.running().and_then(|one| one.selected()), cx);
    }

    fn paste(&mut self, cx: &mut Context<Self>) {
        let text = cx.read_from_clipboard().and_then(|item| item.text());
        if let (Some(terminal), Some(text)) = (self.running(), text) {
            let bytes = pasted(&text, terminal.screen().modes.bracketed_paste);
            self.write(bytes, cx);
        }
    }

    fn spot(&self, at: Point<Pixels>) -> Spot {
        let x = ((at.x - self.origin.x) / self.cell.width).max(0.);
        let y = ((at.y - self.origin.y) / self.cell.height).max(0.);
        let (columns, rows) = self.size.map_or((1, 1), |size| (size.columns, size.rows));
        Spot {
            column: (x as u16).min(columns - 1),
            row: (y as u16).min(rows - 1),
            right: x >= f32::from(columns) || x.fract() >= 0.5,
        }
    }

    fn press(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.clone().focus(window, cx);
        let spot = self.spot(event.position);
        if let Some(terminal) = self.running() {
            terminal.select(match event.click_count {
                _ if event.modifiers.shift => Select::To(spot),
                1 => Select::Characters(spot),
                2 => Select::Word(spot),
                _ => Select::Line(spot),
            });
            self.selecting = true;
        }
        cx.notify();
    }

    fn turn(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        let Some(terminal) = self.running().cloned() else {
            return;
        };
        self.wheel += match event.delta {
            ScrollDelta::Pixels(delta) => delta.y / self.cell.height.max(px(1.)),
            ScrollDelta::Lines(delta) => delta.y * 3.,
        };
        let lines = self.wheel.trunc();
        self.wheel -= lines;
        let lines = lines as i32;
        if lines == 0 {
            return;
        }
        let modes = terminal.screen().modes;
        let count = lines.unsigned_abs().min(100) as usize;
        if modes.mouse && !event.modifiers.shift {
            let spot = self.spot(event.position);
            let button = if lines > 0 { 64 } else { 65 };
            let report = format!("\x1b[<{button};{};{}M", spot.column + 1, spot.row + 1);
            terminal.write(report.repeat(count).into_bytes());
        } else if modes.wheel_as_arrows {
            let start = if modes.cursor_keys { "\x1bO" } else { "\x1b[" };
            let arrow = format!("{start}{}", if lines > 0 { 'A' } else { 'B' });
            terminal.write(arrow.repeat(count).into_bytes());
        } else {
            terminal.scroll(Scroll::Lines(lines));
        }
        cx.notify();
    }

    /// The size of the panel in this frame, and what to draw in it.
    fn laid_out(
        &mut self,
        bounds: Bounds<Pixels>,
        cell: Size<Pixels>,
        cx: &mut Context<Self>,
    ) -> Option<Screen> {
        let count = |space: Pixels, one: Pixels| (space / one).floor().clamp(1., 1000.) as u16;
        let size = GridSize {
            columns: count(bounds.size.width, cell.width),
            rows: count(bounds.size.height, cell.height),
            cell: (
                f32::from(cell.width).round() as u16,
                f32::from(cell.height).round() as u16,
            ),
        };
        self.origin = bounds.origin;
        self.cell = cell;
        self.size = Some(size);
        if matches!(self.shell, Shell::Waiting) {
            self.start(size, cx);
        }
        let terminal = self.running()?;
        terminal.resize(size);
        let p = palette(cx);
        terminal.set_colors(Colors {
            foreground: plain(p.text),
            background: plain(p.editor),
            ansi: p.ansi.map(plain),
        });
        let screen = terminal.screen();
        self.cursor = screen.cursor;
        Some(screen)
    }

    /// What is on the screen, for the visual test.
    #[cfg(feature = "visual-test")]
    pub(crate) fn text(&self) -> String {
        let screen = self.running().map(|one| one.screen()).unwrap_or_default();
        let rows = screen.rows.iter().map(|row| {
            row.iter().fold((String::new(), 0), |(mut line, end), run| {
                line.extend((end..run.column).map(|_| ' '));
                (line + &run.text, run.column + run.columns)
            })
        });
        rows.map(|(line, _)| line).collect::<Vec<_>>().join("\n")
    }
}

/// `0xRRGGBB`
fn plain(color: Hsla) -> u32 {
    u32::from(Rgba::from(color)) >> 8
}

fn paint_color(color: Color, p: &Palette) -> Hsla {
    match color {
        Color::Foreground => p.text,
        Color::Background => p.editor,
        Color::Ansi(index) => p.ansi[usize::from(index)],
        Color::Rgb(r, g, b) => rgb(u32::from_be_bytes([0, r, g, b])).into(),
    }
}

/// A frame, ready to be painted.
struct Frame {
    backgrounds: Vec<(Bounds<Pixels>, Hsla)>,
    text: Vec<(Point<Pixels>, ShapedLine)>,
    cursor: Option<(Bounds<Pixels>, CursorShape)>,
    over_cursor: Option<(Point<Pixels>, ShapedLine)>,
    cell: Size<Pixels>,
}

fn prepare(
    view: &Entity<TerminalPanel>,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) -> Frame {
    let family = cx.theme().mono_font_family.clone();
    let font_size = cx.theme().mono_font_size;
    let regular = Font {
        // One character is one cell.
        features: FontFeatures::disable_ligatures(),
        ..font(family)
    };
    let system = window.text_system().clone();
    let id = system.resolve_font(&regular);
    let advance = system.em_advance(id, font_size).unwrap_or(font_size * 0.6);
    let scale = window.scale_factor();
    // Whole device pixels: frames drawn with characters have no gaps.
    let whole = |length: Pixels| px((f32::from(length) * scale).round().max(1.) / scale);
    let height = system.ascent(id, font_size).abs() + system.descent(id, font_size).abs();
    let cell = size(whole(advance), whole(height));
    let screen = view.update(cx, |this, cx| this.laid_out(bounds, cell, cx));
    let mut frame = Frame {
        backgrounds: Vec::new(),
        text: Vec::new(),
        cursor: None,
        over_cursor: None,
        cell,
    };
    let Some(screen) = screen else {
        return frame;
    };
    let p = palette(cx).clone();
    let place = |column: u16, row: u16| {
        let x = cell.width * f32::from(column);
        bounds.origin + point(x, cell.height * f32::from(row))
    };
    let shape = |text: String, style: &Style, color: Hsla| {
        let run = TextRun {
            len: text.len(),
            font: Font {
                weight: if style.bold {
                    FontWeight::BOLD
                } else {
                    FontWeight::NORMAL
                },
                style: if style.italic {
                    FontStyle::Italic
                } else {
                    FontStyle::Normal
                },
                ..regular.clone()
            },
            color,
            background_color: None,
            underline: style.underline.then(|| UnderlineStyle {
                thickness: px(1.),
                color: Some(color),
                wavy: false,
            }),
            strikethrough: style.strikeout.then(|| StrikethroughStyle {
                thickness: px(1.),
                color: Some(color),
            }),
        };
        // A wide character is alone in its run.
        system.shape_line(text.into(), font_size, &[run], Some(cell.width))
    };
    let selection = p.accent.opacity(0.35);
    for (row, runs) in screen.rows.iter().enumerate() {
        let row = row as u16;
        for run in runs {
            let at = place(run.column, row);
            let area = Bounds::new(at, size(cell.width * f32::from(run.columns), cell.height));
            if run.style.background != Color::Background {
                let color = paint_color(run.style.background, &p);
                frame.backgrounds.push((area, color));
            }
            if run.style.selected {
                frame.backgrounds.push((area, selection));
            }
            if run.text.trim().is_empty() && !run.style.underline && !run.style.strikeout {
                continue;
            }
            let color = paint_color(run.style.foreground, &p);
            let color = if run.style.dim {
                color.opacity(0.6)
            } else {
                color
            };
            let line = shape(run.text.clone(), &run.style, color);
            frame.text.push((at, line));
        }
    }
    let normal = Style {
        foreground: Color::Foreground,
        background: Color::Background,
        bold: false,
        italic: false,
        dim: false,
        underline: false,
        strikeout: false,
        selected: false,
    };
    if let Some(cursor) = screen.cursor {
        let at = place(cursor.column, cursor.row);
        let composing = view.read(cx).composing.clone();
        if !composing.is_empty() {
            let underlined = Style {
                underline: true,
                ..normal
            };
            let line = system.shape_line(
                composing.clone().into(),
                font_size,
                &[TextRun {
                    len: composing.len(),
                    font: regular.clone(),
                    color: p.text,
                    background_color: Some(p.editor),
                    underline: underlined.underline.then(|| UnderlineStyle {
                        thickness: px(1.),
                        color: Some(p.text),
                        wavy: false,
                    }),
                    strikethrough: None,
                }],
                None,
            );
            frame.over_cursor = Some((at, line));
            return frame;
        }
        let covered = screen.rows.get(usize::from(cursor.row)).and_then(|runs| {
            let in_run = |run: &&bc_engine::terminal::Run| {
                (run.column..run.column + run.columns).contains(&cursor.column)
            };
            let run = runs.iter().find(in_run)?;
            let alone = run.text.chars().count() != usize::from(run.columns);
            let skip = usize::from(cursor.column - run.column);
            let text: String = if alone {
                run.text.clone()
            } else {
                run.text.chars().skip(skip).take(1).collect()
            };
            Some((text, run.columns == 2 && alone, run.style))
        });
        let columns = if covered.as_ref().is_some_and(|(_, wide, _)| *wide) {
            2.
        } else {
            1.
        };
        let area = Bounds::new(at, size(cell.width * columns, cell.height));
        frame.cursor = Some((area, cursor.shape));
        if cursor.shape == CursorShape::Block
            && let Some((text, _, style)) = covered
        {
            frame.over_cursor = Some((at, shape(text, &style, p.editor)));
        }
    }
    frame
}

fn paint(
    view: &Entity<TerminalPanel>,
    bounds: Bounds<Pixels>,
    frame: Frame,
    window: &mut Window,
    cx: &mut App,
) {
    let focus = view.read(cx).focus.clone();
    window.handle_input(&focus, ElementInputHandler::new(bounds, view.clone()), cx);
    if view.read(cx).selecting {
        // The mouse may leave the panel while it selects.
        let panel = view.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
            if phase == DispatchPhase::Bubble && event.dragging() {
                panel.update(cx, |this, cx| {
                    if let Some(terminal) = this.running() {
                        terminal.select(Select::To(this.spot(event.position)));
                        cx.notify();
                    }
                });
            }
        });
        let panel = view.clone();
        window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
            if phase == DispatchPhase::Bubble {
                panel.update(cx, |this, cx| {
                    this.selecting = false;
                    cx.notify();
                });
            }
        });
    }
    let color = palette(cx).text;
    let height = frame.cell.height;
    let draw = |(at, line): &(Point<Pixels>, ShapedLine), window: &mut Window, cx: &mut App| {
        let _ = line.paint_background(*at, height, TextAlign::Left, None, window, cx);
        let _ = line.paint(*at, height, TextAlign::Left, None, window, cx);
    };
    window.with_content_mask(Some(ContentMask { bounds }), |window| {
        for (area, color) in &frame.backgrounds {
            window.paint_quad(fill(*area, *color));
        }
        for line in &frame.text {
            draw(line, window, cx);
        }
        let focused = focus.is_focused(window);
        if let Some((area, shape)) = frame.cursor {
            let thin = px(2.);
            match shape {
                _ if !focused => {
                    window.paint_quad(outline(area, color.opacity(0.6), BorderStyle::Solid));
                }
                CursorShape::Block => window.paint_quad(fill(area, color)),
                CursorShape::Beam => {
                    let line = Bounds::new(area.origin, size(thin, area.size.height));
                    window.paint_quad(fill(line, color));
                }
                CursorShape::Underline => {
                    let top = area.bottom_left() - point(px(0.), thin);
                    let line = Bounds::new(top, size(area.size.width, thin));
                    window.paint_quad(fill(line, color));
                }
            }
        }
        if let Some(line) = &frame.over_cursor
            && (focused || frame.cursor.is_none())
        {
            draw(line, window, cx);
        }
    });
}

impl Focusable for TerminalPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for TerminalPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx).clone();
        let folder = match (&self.place, self.folder.file_name()) {
            // The name of a chat's own folder means nothing to the user.
            (Workdir::Scratch(_), _) => t::menu_terminal().to_owned(),
            (_, Some(name)) => name.to_string_lossy().into_owned(),
            (_, None) => self.folder.display().to_string(),
        };
        let title = self.status.title.clone().filter(|t| !t.trim().is_empty());
        let note = match &self.shell {
            Shell::Failed(error) => Some(error.clone()),
            _ => self.status.ended.map(|ended| match ended.code {
                Some(code) => t::terminal_ended_code(code),
                None => t::terminal_ended().to_owned(),
            }),
        };
        let icon_button = |id: &'static str, glyph: Glyph, tip: &'static str| {
            Button::new(id)
                .ghost()
                .xsmall()
                .icon(Icon::new(glyph))
                .tooltip(tip)
        };
        let header = h_flex()
            .w_full()
            .h(px(32.))
            .flex_shrink_0()
            .px_3()
            .gap_2()
            .text_xs()
            .text_color(p.text_muted)
            .child(Icon::new(Glyph::SquareTerminal).xsmall())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(title.unwrap_or(folder)),
            )
            .when_some(note, |s, note| {
                s.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(p.warning_foreground)
                        .child(note),
                )
                .child(
                    Button::new("terminal-again")
                        .outline()
                        .xsmall()
                        .label(t::terminal_again())
                        .on_click(cx.listener(|this, _, window, cx| this.again(window, cx))),
                )
            })
            .child(
                icon_button("terminal-end", Glyph::Trash, t::terminal_end())
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(Leave::Close))),
            )
            .child(
                icon_button("terminal-hide", Glyph::ChevronDown, t::terminal_hide())
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(Leave::Hide))),
            );
        let (view, drawn) = (cx.entity(), cx.entity());
        v_flex()
            .size_full()
            .bg(p.editor)
            .border_t_1()
            .border_color(p.border)
            .child(header)
            .child(
                div()
                    .id("terminal")
                    .key_context(CONTEXT)
                    .track_focus(&self.focus)
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .px(px(PADDING))
                    .pb(px(PADDING / 2.))
                    .cursor(CursorStyle::IBeam)
                    .on_key_down(cx.listener(Self::key))
                    .on_action(cx.listener(|this, _: &Copy, _, cx| this.copy(cx)))
                    .on_action(cx.listener(|this, _: &Paste, _, cx| this.paste(cx)))
                    .on_action(cx.listener(|this, _: &SelectAll, _, cx| {
                        if let Some(terminal) = this.running() {
                            terminal.select(Select::All);
                            cx.notify();
                        }
                    }))
                    .on_mouse_down(MouseButton::Left, cx.listener(Self::press))
                    .on_scroll(cx.listener(|this, event, _, cx| this.turn(event, cx)))
                    .child(
                        canvas(
                            move |bounds, window, cx| prepare(&view, bounds, window, cx),
                            move |bounds, frame, window, cx| {
                                paint(&drawn, bounds, frame, window, cx)
                            },
                        )
                        .size_full(),
                    )
                    .context_menu(|menu, _, _| {
                        menu.menu(t::menu_copy(), Box::new(Copy))
                            .menu(t::menu_paste(), Box::new(Paste))
                            .separator()
                            .menu(t::menu_select_all(), Box::new(SelectAll))
                    }),
            )
    }
}

impl EntityInputHandler for TerminalPanel {
    fn text_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        None
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: 0..0,
            reversed: false,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let length = self.composing.encode_utf16().count();
        (length > 0).then_some(0..length)
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.composing.clear();
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.composing.clear();
        self.write(text.as_bytes().to_vec(), cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.composing = text.to_owned();
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let cursor = self.cursor?;
        let x = self.cell.width * f32::from(cursor.column);
        let y = self.cell.height * f32::from(cursor.row);
        Some(Bounds::new(self.origin + point(x, y), self.cell))
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::{CONTEXT, Copy, KeyBinding, KeyContext, Keystroke, bindings};
    use gpui_kit::Keymap;

    #[test]
    fn the_window_leaves_tab_and_ctrl_c_to_the_programs() {
        // As GPUI Kit binds them for the root of every window.
        let mut keymap = Keymap::new(
            ["tab", "shift-tab", "ctrl-c"]
                .map(|key| KeyBinding::new(key, Copy, Some("Root")))
                .into(),
        );
        keymap.add_bindings(bindings());
        let context = ["Root", CONTEXT].map(|name| KeyContext::parse(name).unwrap());
        let mut left = vec!["tab", "shift-tab"];
        if !cfg!(target_os = "macos") {
            left.push("ctrl-c");
        }
        for key in left {
            let typed = [Keystroke::parse(key).unwrap()];
            assert_eq!(keymap.bindings_for_input(&typed, &context[..1]).0.len(), 1);
            assert!(keymap.bindings_for_input(&typed, &context).0.is_empty());
        }
    }
}
