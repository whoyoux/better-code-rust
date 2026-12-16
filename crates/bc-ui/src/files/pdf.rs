//! A PDF file in the file panel (PNL-07): its pages one under another. Only
//! the pages in the window are drawn. All places here are in points of the
//! file, from the top of the first page, until they are shown.
use crate::theme::palette;
use bc_engine::{
    EngineHandle,
    pdf::{Area, PageSize, PageText, PdfDocument, PdfOpen},
};
use bc_i18n::ui as t;
use gpui_kit::component::{
    Disableable as _, Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Copy, Escape, Input, InputEvent, InputState, SelectAll},
    scroll::ScrollableElement as _,
    v_flex,
};
use gpui_kit::{assets::IconName as Glyph, prelude::FluentBuilder as _, *};
use image::{Frame, RgbaImage};
use std::{
    cell::Cell, collections::HashMap, ops::Range, path::PathBuf, rc::Rc, sync::Arc, time::Duration,
};

const CONTEXT: &str = "Pdf";
/// Between two pages, in points.
const GAP: f32 = 10.;
/// Beside a page that fits the width, in pixels.
const MARGIN: f32 = 12.;
const ZOOM: (f32, f32) = (0.1, 5.);
/// Pixels an arrow key scrolls.
const LINE: f32 = 48.;

pub(crate) fn install(cx: &mut App) {
    let (copy, all) = match cfg!(target_os = "macos") {
        true => ("cmd-c", "cmd-a"),
        false => ("ctrl-c", "ctrl-a"),
    };
    cx.bind_keys([
        KeyBinding::new(copy, Copy, Some(CONTEXT)),
        KeyBinding::new(all, SelectAll, Some(CONTEXT)),
    ]);
}

/// Where the pages lie.
struct Sheet {
    pages: Vec<PageSize>,
    tops: Vec<f32>,
    width: f32,
    height: f32,
}

impl Sheet {
    fn new(pages: &[PageSize]) -> Self {
        let mut height = GAP;
        let tops = pages
            .iter()
            .map(|page| {
                let top = height;
                height += page.height + GAP;
                top
            })
            .collect();
        Self {
            pages: pages.to_vec(),
            tops,
            width: pages.iter().fold(1., |most, page| page.width.max(most)),
            height,
        }
    }

    /// The page at `y`, or the one above it.
    fn at(&self, y: f32) -> usize {
        self.tops.partition_point(|top| *top <= y).max(1) - 1
    }

    fn between(&self, top: f32, bottom: f32) -> Range<usize> {
        let first = self.at(top);
        let gone = self.tops[first] + self.pages[first].height < top;
        let end = self.tops.partition_point(|page| *page < bottom);
        let first = first + usize::from(gone);
        first..end.max(first)
    }
}

/// A place in the text of a page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Spot {
    page: usize,
    at: usize,
}

/// What of the text of `page` is between two places.
fn part(selected: (Spot, Spot), page: usize, length: usize) -> Range<usize> {
    let (from, to) = (selected.0.min(selected.1), selected.0.max(selected.1));
    if page < from.page || page > to.page {
        return 0..0;
    }
    let start = if page == from.page { from.at } else { 0 };
    let end = if page == to.page { to.at } else { length };
    start.min(length)..end.min(length)
}

struct Drawn {
    scale: f32,
    /// `None` when the page cannot be drawn.
    image: Option<Arc<RenderImage>>,
}

struct Search {
    input: Entity<InputState>,
    typed: SharedString,
    hits: Vec<(usize, Range<usize>)>,
    at: usize,
    looking: Option<Task<()>>,
    _events: Subscription,
}

struct Pages {
    document: Arc<dyn PdfDocument>,
    sheet: Sheet,
    drawn: HashMap<usize, Drawn>,
    drawing: HashMap<usize, (f32, Task<()>)>,
    texts: HashMap<usize, Rc<PageText>>,
    reading: HashMap<usize, Task<()>>,
    selected: Option<(Spot, Spot)>,
    selecting: bool,
    search: Option<Search>,
}

enum Stage {
    Loading,
    Locked {
        input: Entity<InputState>,
        wrong: bool,
        _events: Subscription,
    },
    Failed(fn() -> &'static str),
    Open(Box<Pages>),
}

/// What of the old view stays when the file has changed.
#[derive(Clone, Copy, Default)]
pub(crate) struct Place {
    top: f32,
    zoom: Option<f32>,
}

pub(crate) struct PdfPreview {
    engine: EngineHandle,
    root: PathBuf,
    path: PathBuf,
    stage: Stage,
    opening: Option<Task<()>>,
    focus: FocusHandle,
    scroll: ScrollHandle,
    viewport: Rc<Cell<(f32, f32)>>,
    /// `None` fits the width.
    zoom: Option<f32>,
    /// Pixels per point in the last frame, 0 before the first.
    scale: f32,
    /// The point of the viewport that stays where it is when the scale changes.
    anchor: Option<(f32, f32)>,
    start: f32,
}

impl PdfPreview {
    pub(crate) fn new(
        engine: EngineHandle,
        (root, path): (PathBuf, PathBuf),
        place: Place,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.on_release(|this, cx| {
            if let Stage::Open(pages) = &mut this.stage {
                for drawn in pages.drawn.drain().filter_map(|(_, drawn)| drawn.image) {
                    cx.drop_image(drawn, None);
                }
            }
        })
        .detach();
        let mut this = Self {
            engine,
            root,
            path,
            stage: Stage::Loading,
            opening: None,
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            viewport: Rc::default(),
            zoom: place.zoom,
            scale: 0.,
            anchor: None,
            start: place.top,
        };
        this.open(None, window, cx);
        this
    }

    pub(crate) fn place(&self) -> Place {
        let top = match self.scale > 0. {
            true => -f32::from(self.scroll.offset().y) / self.scale,
            false => self.start,
        };
        Place {
            top,
            zoom: self.zoom,
        }
    }

    pub(crate) fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    /// The password goes to the reader and is not kept.
    fn open(&mut self, password: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let given = password.is_some();
        let (root, path) = (self.root.clone(), self.path.clone());
        let request = self.engine.open_pdf(root, path, password);
        self.opening = Some(cx.spawn_in(window, async move |view, cx| {
            let opened = request.await;
            let _ = view.update_in(cx, |this, window, cx| {
                this.opening = None;
                match opened {
                    Ok(PdfOpen::Ready(document)) if !document.pages().is_empty() => {
                        let asked = matches!(this.stage, Stage::Locked { .. });
                        this.stage = Stage::Open(Box::new(Pages {
                            sheet: Sheet::new(document.pages()),
                            document,
                            drawn: HashMap::new(),
                            drawing: HashMap::new(),
                            texts: HashMap::new(),
                            reading: HashMap::new(),
                            selected: None,
                            selecting: false,
                            search: None,
                        }));
                        if asked {
                            this.focus.focus(window, cx);
                        }
                    }
                    Ok(PdfOpen::Password) => this.lock(given, window, cx),
                    Ok(PdfOpen::TooLarge) => this.stage = Stage::Failed(t::pdf_too_large),
                    Ok(PdfOpen::Ready(_) | PdfOpen::Invalid) | Err(_) => {
                        this.stage = Stage::Failed(t::pdf_invalid);
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn lock(&mut self, tried: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Stage::Locked { wrong, .. } = &mut self.stage {
            *wrong = tried;
            return;
        }
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder(t::pdf_password())
        });
        let events = cx.subscribe_in(&input, window, |this, _, event, window, cx| {
            if let InputEvent::PressEnter { .. } = event {
                this.unlock(window, cx);
            }
        });
        if self.focus.is_focused(window) {
            input.update(cx, |s, cx| s.focus(window, cx));
        }
        self.stage = Stage::Locked {
            input,
            wrong: tried,
            _events: events,
        };
    }

    fn unlock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Stage::Locked { input, wrong, .. } = &mut self.stage else {
            return;
        };
        let typed = input.read(cx).value().to_string();
        if typed.is_empty() || self.opening.is_some() {
            return;
        }
        *wrong = false;
        input.update(cx, |s, cx| s.set_value("", window, cx));
        self.open(Some(typed), window, cx);
    }

    fn pages(&self) -> Option<&Pages> {
        match &self.stage {
            Stage::Open(pages) => Some(pages),
            _ => None,
        }
    }

    fn pages_mut(&mut self) -> Option<&mut Pages> {
        match &mut self.stage {
            Stage::Open(pages) => Some(pages),
            _ => None,
        }
    }

    /// Pixels from the left side of the content to a page.
    fn left(&self, page: PageSize, sheet: &Sheet) -> f32 {
        (self.content(sheet) - page.width * self.scale) * 0.5
    }

    fn content(&self, sheet: &Sheet) -> f32 {
        (sheet.width * self.scale + MARGIN * 2.).max(self.viewport.get().0)
    }

    fn wanted(&self, sheet: &Sheet) -> f32 {
        let fits = (self.viewport.get().0 - MARGIN * 2.) / sheet.width;
        self.zoom.unwrap_or(fits).clamp(ZOOM.0, ZOOM.1)
    }

    /// Takes the scale of this frame and keeps the page where it was.
    fn rescale(&mut self) {
        let Stage::Open(pages) = &self.stage else {
            return;
        };
        let (old, new) = (self.scale, self.wanted(&pages.sheet));
        let anchor = self.anchor.take();
        if old == new {
            return;
        }
        if old == 0. {
            self.scale = new;
            self.scroll.set_offset(point(px(0.), px(-self.start * new)));
            return;
        }
        let (x, y) = anchor.unwrap_or((self.viewport.get().0 * 0.5, 0.));
        let offset = self.scroll.offset();
        let half = self.content(&pages.sheet) * 0.5;
        let place = (
            (x - f32::from(offset.x) - half) / old,
            (y - f32::from(offset.y)) / old,
        );
        self.scale = new;
        let half = self.content(&pages.sheet) * 0.5;
        self.scroll.set_offset(point(
            px((x - place.0 * new - half).min(0.)),
            px((y - place.1 * new).min(0.)),
        ));
    }

    fn magnify(&mut self, factor: f32, anchor: Option<(f32, f32)>, cx: &mut Context<Self>) {
        let (width, height) = self.viewport.get();
        self.anchor = Some(anchor.unwrap_or((width * 0.5, height * 0.5)));
        self.zoom = Some((self.scale * factor).clamp(ZOOM.0, ZOOM.1));
        cx.notify();
    }

    fn roll(&mut self, pixels: f32, cx: &mut Context<Self>) {
        let (offset, most) = (self.scroll.offset(), self.scroll.max_offset());
        let y = (offset.y - px(pixels)).clamp(-most.y.abs(), px(0.));
        self.scroll.set_offset(point(offset.x, y));
        cx.notify();
    }

    /// The page in the upper half of the window, as its number shows.
    fn current(&self) -> usize {
        let Some(pages) = self.pages().filter(|_| self.scale > 0.) else {
            return 0;
        };
        let top = -f32::from(self.scroll.offset().y) + self.viewport.get().1 * 0.4;
        pages.sheet.at(top / self.scale)
    }

    fn spot(&self, position: Point<Pixels>) -> Option<Spot> {
        let pages = self.pages().filter(|_| self.scale > 0.)?;
        let at = position - self.scroll.bounds().origin - self.scroll.offset();
        let y = f32::from(at.y) / self.scale;
        let page = pages.sheet.at(y);
        let size = pages.sheet.pages[page];
        let x = (f32::from(at.x) - self.left(size, &pages.sheet)) / self.scale;
        let text = pages.texts.get(&page)?;
        Some(Spot {
            page,
            at: text.nearest(x, y - pages.sheet.tops[page]),
        })
    }

    fn pressed(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        let spot = self.spot(event.position);
        let Some(pages) = self.pages_mut() else {
            return;
        };
        pages.selecting = spot.is_some() && event.click_count == 1;
        pages.selected = spot.map(|spot| match pages.selected {
            Some((from, _)) if event.modifiers.shift => (from, spot),
            _ if event.click_count > 1 => {
                let word = pages.texts[&spot.page].word(spot.at);
                let at = |at| Spot { at, ..spot };
                (at(word.start), at(word.end))
            }
            _ => (spot, spot),
        });
        cx.notify();
    }

    fn moved(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if !self.pages().is_some_and(|pages| pages.selecting) {
            return;
        }
        let held = event.pressed_button == Some(MouseButton::Left);
        let spot = self.spot(event.position);
        let Some(pages) = self.pages_mut() else {
            return;
        };
        pages.selecting = held;
        if let (true, Some(spot), Some((_, to))) = (held, spot, &mut pages.selected)
            && *to != spot
        {
            *to = spot;
            cx.notify();
        }
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        let Some(pages) = self.pages() else { return };
        let Some(selected) = pages.selected.filter(|(from, to)| from != to) else {
            return;
        };
        let (from, to) = (selected.0.min(selected.1), selected.0.max(selected.1));
        let last = to.page.min(pages.sheet.pages.len() - 1);
        let document = pages.document.clone();
        cx.spawn(async move |_, cx| {
            let mut copied = String::new();
            for page in from.page..=last {
                let text = document.text(page).await.unwrap_or_default().text;
                if page > from.page {
                    copied.push('\n');
                }
                copied.push_str(&text[part(selected, page, text.len())]);
            }
            cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string(copied)));
        })
        .detach();
    }

    fn select_all(&mut self, cx: &mut Context<Self>) {
        if let Some(pages) = self.pages_mut() {
            let end = Spot {
                page: pages.sheet.pages.len() - 1,
                at: usize::MAX,
            };
            pages.selected = Some((Spot { page: 0, at: 0 }, end));
            cx.notify();
        }
    }

    pub(crate) fn find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pages) = self.pages_mut() else {
            return;
        };
        if let Some(search) = &pages.search {
            search.input.update(cx, |s, cx| {
                let end = s.value().len();
                s.focus(window, cx);
                s.set_selected_range(0..end, cx);
            });
            return;
        }
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(t::pdf_find()));
        let events = cx.subscribe_in(&input, window, |this, _, event, _, cx| match event {
            InputEvent::Change => this.look_for(cx),
            InputEvent::PressEnter { shift, .. } => this.step(*shift, cx),
            _ => {}
        });
        input.update(cx, |s, cx| s.focus(window, cx));
        pages.search = Some(Search {
            input,
            typed: SharedString::default(),
            hits: Vec::new(),
            at: 0,
            looking: None,
            _events: events,
        });
        cx.notify();
    }

    fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(pages) = self.pages_mut() {
            pages.search = None;
        }
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// Goes through the pages and shows what it finds on the way.
    fn look_for(&mut self, cx: &mut Context<Self>) {
        let begin = self.current();
        let Some(pages) = self.pages_mut() else {
            return;
        };
        let (count, document) = (pages.sheet.pages.len(), pages.document.clone());
        let Some(search) = &mut pages.search else {
            return;
        };
        let typed = search.input.read(cx).value();
        // Enter says so too, with the same text.
        if search.typed == typed {
            return;
        }
        search.typed = typed.clone();
        search.hits.clear();
        search.at = 0;
        search.looking = None;
        cx.notify();
        if typed.trim().is_empty() {
            return;
        }
        search.looking = Some(cx.spawn(async move |view, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(150))
                .await;
            let mut shown = false;
            for page in 0..count {
                let text = document.text(page).await.unwrap_or_default();
                let found = text.find(&typed);
                if found.is_empty() {
                    continue;
                }
                let kept = view.update(cx, |this, cx| {
                    let Some(pages) = this.pages_mut() else {
                        return;
                    };
                    pages.texts.entry(page).or_insert_with(|| Rc::new(text));
                    let Some(search) = &mut pages.search else {
                        return;
                    };
                    let first = search.hits.len();
                    search.hits.extend(found.into_iter().map(|hit| (page, hit)));
                    if !shown && page >= begin {
                        shown = true;
                        search.at = first;
                        this.reveal(cx);
                    }
                    cx.notify();
                });
                if kept.is_err() {
                    return;
                }
            }
            let _ = view.update(cx, |this, cx| {
                if let Some(search) = this.pages_mut().and_then(|p| p.search.as_mut()) {
                    search.looking = None;
                }
                if !shown {
                    this.reveal(cx);
                }
                cx.notify();
            });
        }));
    }

    fn step(&mut self, back: bool, cx: &mut Context<Self>) {
        if let Some(search) = self.pages_mut().and_then(|p| p.search.as_mut())
            && !search.hits.is_empty()
        {
            let count = search.hits.len();
            search.at = (search.at + if back { count - 1 } else { 1 }) % count;
            self.reveal(cx);
        }
    }

    /// Brings the chosen match into the window.
    fn reveal(&mut self, cx: &mut Context<Self>) {
        let Some(pages) = self.pages().filter(|_| self.scale > 0.) else {
            return;
        };
        let hit = pages.search.as_ref().and_then(|s| s.hits.get(s.at));
        let Some((page, area)) = hit.and_then(|(page, range)| {
            let areas = pages.texts.get(page)?.areas(range);
            Some((*page, *areas.first()?))
        }) else {
            return;
        };
        let (width, height) = self.viewport.get();
        let offset = self.scroll.offset();
        let top = (pages.sheet.tops[page] + area.top) * self.scale;
        let left = self.left(pages.sheet.pages[page], &pages.sheet);
        let (left, right) = (
            left + area.left * self.scale,
            left + area.right * self.scale,
        );
        let seen = |from: f32, to: f32, offset: Pixels, extent: f32| {
            from + f32::from(offset) >= 0. && to + f32::from(offset) <= extent
        };
        let mut to = offset;
        if !seen(top, top + LINE, offset.y, height) {
            to.y = px((height * 0.3 - top).min(0.));
        }
        if !seen(left, right, offset.x, width) {
            to.x = px((width * 0.3 - left).min(0.));
        }
        self.scroll.set_offset(to);
        cx.notify();
    }

    /// Asks for what is in the window and forgets the rest.
    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Range<usize> {
        let top = -f32::from(self.scroll.offset().y) / self.scale;
        let height = self.viewport.get().1 / self.scale;
        let scale = self.scale * window.scale_factor();
        let Some(pages) = self.pages_mut() else {
            return 0..0;
        };
        let seen = pages.sheet.between(top, top + height);
        let count = pages.sheet.pages.len();
        let near = seen.start.saturating_sub(1)..(seen.end + 1).min(count);
        pages.drawing.retain(|page, _| near.contains(page));
        let gone = pages.drawn.extract_if(|page, _| !near.contains(page));
        for image in gone.filter_map(|(_, drawn)| drawn.image) {
            cx.drop_image(image, Some(window));
        }
        // What is in the window comes first.
        let around = near.filter(|page| !seen.contains(page));
        for page in seen.clone().chain(around) {
            let drawn = pages.drawn.get(&page).map(|drawn| drawn.scale);
            let asked = pages.drawing.get(&page).map(|(scale, _)| *scale);
            if drawn != Some(scale) && asked != Some(scale) {
                let request = pages.document.draw(page, scale);
                let task = cx.spawn_in(window, async move |view, cx| {
                    let image = request.await.and_then(|image| {
                        RgbaImage::from_raw(image.width, image.height, image.bgra)
                    });
                    let image = image.map(|i| Arc::new(RenderImage::new(vec![Frame::new(i)])));
                    let _ = view.update_in(cx, |this, window, cx| {
                        let Some(pages) = this.pages_mut() else {
                            return;
                        };
                        let old = pages.drawn.insert(page, Drawn { scale, image });
                        if let Some(image) = old.and_then(|old| old.image) {
                            cx.drop_image(image, Some(window));
                        }
                        pages.drawing.remove(&page);
                        cx.notify();
                    });
                });
                pages.drawing.insert(page, (scale, task));
            }
        }
        for page in seen.clone() {
            if pages.texts.contains_key(&page) || pages.reading.contains_key(&page) {
                continue;
            }
            let request = pages.document.text(page);
            let task = cx.spawn(async move |view, cx| {
                let text = Rc::new(request.await.unwrap_or_default());
                let _ = view.update(cx, |this, cx| {
                    if let Some(pages) = this.pages_mut() {
                        pages.texts.insert(page, text);
                        pages.reading.remove(&page);
                        cx.notify();
                    }
                });
            });
            pages.reading.insert(page, task);
        }
        seen
    }

    fn page(&self, number: usize, pages: &Pages, cx: &App) -> Div {
        let p = palette(cx);
        let size = pages.sheet.pages[number];
        let scale = self.scale;
        let over = |area: &Area, color: Hsla| {
            div()
                .absolute()
                .left(px(area.left * scale))
                .top(px(area.top * scale))
                .w(px((area.right - area.left) * scale))
                .h(px((area.bottom - area.top) * scale))
                .bg(color)
        };
        let mut lights = Vec::new();
        if let Some(text) = pages.texts.get(&number) {
            if let Some(selected) = pages.selected {
                let range = part(selected, number, text.text.len());
                let areas = text.areas(&range);
                lights.extend(areas.iter().map(|area| over(area, p.accent.opacity(0.3))));
            }
            if let Some(search) = &pages.search {
                let first = search.hits.partition_point(|(page, _)| *page < number);
                let hits = search.hits.iter().enumerate().skip(first);
                for (at, (_, range)) in hits.take_while(|(_, (page, _))| *page == number) {
                    let strength = if at == search.at { 0.6 } else { 0.25 };
                    let areas = text.areas(range);
                    let color = p.warning.opacity(strength);
                    lights.extend(areas.iter().map(|area| over(area, color)));
                }
            }
        }
        let drawn = pages.drawn.get(&number);
        let failed = drawn.is_some_and(|drawn| drawn.image.is_none());
        div()
            .absolute()
            .left(px(self.left(size, &pages.sheet)))
            .top(px(pages.sheet.tops[number] * scale))
            .w(px(size.width * scale))
            .h(px(size.height * scale))
            .overflow_hidden()
            // Paper, in every theme.
            .bg(white())
            .when_some(drawn.and_then(|drawn| drawn.image.clone()), |s, image| {
                s.child(img(ImageSource::Render(image)).size_full())
            })
            .when(failed, |s| {
                s.p_3()
                    .text_sm()
                    .text_color(black().opacity(0.6))
                    .child(t::pdf_page_failed())
            })
            .children(lights)
    }

    fn bar(&self, pages: &Pages, cx: &Context<Self>) -> AnyElement {
        let p = palette(cx);
        let zoom = |id: &'static str, label: &'static str, factor: f32| {
            Button::new(id)
                .ghost()
                .xsmall()
                .label(label)
                .on_click(cx.listener(move |this, _, _, cx| this.magnify(factor, None, cx)))
        };
        h_flex()
            .w_full()
            .flex_shrink_0()
            .px_1()
            .gap_1()
            .text_xs()
            .text_color(p.text_muted)
            .child(div().pr_1().whitespace_nowrap().child(t::found_turn(
                (self.current() + 1) as u64,
                pages.sheet.pages.len() as u64,
            )))
            .child(div().flex_1())
            .child(zoom("pdf-out", "−", 0.8))
            .child(
                div()
                    .min_w(px(36.))
                    .text_center()
                    .child(format!("{:.0}%", self.scale * 100.)),
            )
            .child(zoom("pdf-in", "+", 1.25))
            .child(
                Button::new("pdf-fit")
                    .ghost()
                    .xsmall()
                    .label(t::pdf_fit())
                    .disabled(self.zoom.is_none())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.zoom = None;
                        cx.notify();
                    })),
            )
            .child(
                Button::new("pdf-find")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(Glyph::Search))
                    .tooltip(t::pdf_find())
                    .on_click(cx.listener(|this, _, window, cx| this.find(window, cx))),
            )
            .into_any_element()
    }

    fn search_bar(&self, search: &Search, cx: &Context<Self>) -> AnyElement {
        let p = palette(cx);
        let count = search.hits.len();
        let state = if search.typed.trim().is_empty() {
            String::new()
        } else if count > 0 {
            t::found_turn((search.at + 1) as u64, count as u64)
        } else if search.looking.is_some() {
            t::loading().to_owned()
        } else {
            t::nothing_found().to_owned()
        };
        let step = |id, icon, hint, back| {
            Button::new(id)
                .ghost()
                .xsmall()
                .icon(Icon::new(icon))
                .tooltip(hint)
                .on_click(cx.listener(move |this, _, _, cx| this.step(back, cx)))
        };
        h_flex()
            .id("pdf-search")
            .w_full()
            .flex_shrink_0()
            .px_1()
            .gap_1()
            .capture_action(cx.listener(|this, _: &Escape, window, cx| {
                cx.stop_propagation();
                this.close_find(window, cx);
            }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Input::new(&search.input).small()),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .px_1()
                    .text_xs()
                    .text_color(p.text_muted)
                    .child(state),
            )
            .child(step("pdf-back", Glyph::ChevronUp, t::find_back(), true))
            .child(step("pdf-next", Glyph::ChevronDown, t::find_next(), false))
            .child(
                Button::new("pdf-find-close")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(Glyph::X))
                    .tooltip(t::close())
                    .on_click(cx.listener(|this, _, window, cx| this.close_find(window, cx))),
            )
            .into_any_element()
    }

    fn locked(&self, input: &Entity<InputState>, wrong: bool, cx: &Context<Self>) -> AnyElement {
        let p = palette(cx);
        v_flex()
            .w_full()
            .px_3()
            .py_2()
            .gap_2()
            .text_sm()
            .text_color(p.text_muted)
            .child(t::pdf_locked())
            .child(Input::new(input).small())
            .when(wrong, |s| {
                s.child(
                    div()
                        .text_color(p.error_foreground)
                        .child(t::pdf_password_wrong()),
                )
            })
            .child(
                h_flex().child(
                    Button::new("pdf-unlock")
                        .small()
                        .label(t::pdf_open())
                        .disabled(self.opening.is_some())
                        .on_click(cx.listener(|this, _, window, cx| this.unlock(window, cx))),
                ),
            )
            .into_any_element()
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.focus.is_focused(window) || event.keystroke.modifiers.modified() {
            return;
        }
        let page = self.viewport.get().1 * 0.9;
        match event.keystroke.key.as_str() {
            "up" => self.roll(-LINE, cx),
            "down" => self.roll(LINE, cx),
            "pageup" => self.roll(-page, cx),
            "pagedown" | "space" => self.roll(page, cx),
            "home" => self.roll(f32::MIN, cx),
            "end" => self.roll(f32::MAX, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    /// Everything in the window is drawn (visual test).
    #[cfg(feature = "visual-test")]
    pub(crate) fn settled(&self) -> bool {
        self.opening.is_none()
            && self.pages().is_none_or(|pages| {
                self.scale > 0.
                    && !pages.drawn.is_empty()
                    && pages.drawing.is_empty()
                    && pages.reading.is_empty()
                    && pages.search.as_ref().is_none_or(|s| s.looking.is_none())
            })
    }

    #[cfg(feature = "visual-test")]
    pub(crate) fn state(&self) -> State {
        let pages = self.pages();
        State {
            page: self.current(),
            count: pages.map_or(0, |pages| pages.sheet.pages.len()),
            kept: pages.map_or(0, |pages| pages.drawn.len()),
            hits: pages
                .and_then(|pages| pages.search.as_ref())
                .map_or(0, |search| search.hits.len()),
            locked: matches!(self.stage, Stage::Locked { .. }),
        }
    }

    /// Where in the window `words` of a page begin and end.
    #[cfg(feature = "visual-test")]
    pub(crate) fn ends(&self, page: usize, words: &str) -> (Point<Pixels>, Point<Pixels>) {
        let pages = self.pages().expect("an open file");
        let text = &pages.texts[&page];
        let area = text.areas(&text.find(words)[0])[0];
        let left = self.left(pages.sheet.pages[page], &pages.sheet);
        let place = |x: f32| {
            let y = pages.sheet.tops[page] + (area.top + area.bottom) * 0.5;
            let at = point(px(left + x * self.scale), px(y * self.scale));
            at + self.scroll.offset() + self.scroll.bounds().origin
        };
        (place(area.left + 0.1), place(area.right - 0.1))
    }

    #[cfg(feature = "visual-test")]
    pub(crate) fn grow(&mut self, cx: &mut Context<Self>) {
        self.magnify(1.25, None, cx);
    }
}

#[cfg(feature = "visual-test")]
pub(crate) struct State {
    pub(crate) page: usize,
    pub(crate) count: usize,
    /// Pages held as pictures.
    pub(crate) kept: usize,
    pub(crate) hits: usize,
    pub(crate) locked: bool,
}

impl Render for PdfPreview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let known = self.viewport.get().0 > 0.;
        let seen = if known && self.pages().is_some() {
            self.rescale();
            self.load(window, cx)
        } else {
            0..0
        };
        let p = palette(cx);
        let body = match &self.stage {
            Stage::Loading => super::note(t::loading(), p).into_any_element(),
            Stage::Failed(text) => super::note(text(), p).into_any_element(),
            Stage::Locked { input, wrong, .. } => self.locked(input, *wrong, cx),
            Stage::Open(pages) => {
                let (viewport, view) = (self.viewport.clone(), cx.weak_entity());
                let measure = canvas(
                    move |bounds, window, _| {
                        let size = (bounds.size.width.into(), bounds.size.height.into());
                        if viewport.replace(size) != size {
                            window.on_next_frame(move |_, cx| {
                                let _ = view.update(cx, |_, cx| cx.notify());
                            });
                        }
                    },
                    |_, _, _, _| {},
                );
                let shown = seen.map(|number| self.page(number, pages, cx));
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .bg(p.control)
                    .child(measure.absolute().size_full())
                    .child(
                        div()
                            .id("pdf-pages")
                            .size_full()
                            .overflow_scroll()
                            .track_scroll(&self.scroll)
                            .cursor_text()
                            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                                let keys = event.modifiers;
                                if keys.control || keys.platform {
                                    let dy = f32::from(event.delta.pixel_delta(px(24.)).y);
                                    let at = event.position - this.scroll.bounds().origin;
                                    let factor = (dy * 0.008).clamp(-0.5, 0.5).exp();
                                    this.magnify(factor, Some((at.x.into(), at.y.into())), cx);
                                    cx.stop_propagation();
                                } else {
                                    cx.notify();
                                }
                            }))
                            .on_mouse_down(MouseButton::Left, cx.listener(Self::pressed))
                            .on_mouse_move(cx.listener(|this, e, _, cx| this.moved(e, cx)))
                            .child(
                                div()
                                    .relative()
                                    .w(px(self.content(&pages.sheet)))
                                    .h(px(pages.sheet.height * self.scale))
                                    .children(shown),
                            ),
                    )
                    .vertical_scrollbar(&self.scroll)
                    .horizontal_scrollbar(&self.scroll)
                    .into_any_element()
            }
        };
        let open = self.pages();
        v_flex()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .flex_1()
            .min_h_0()
            .w_full()
            .gap_1()
            .on_action(cx.listener(|this, _: &Copy, _, cx| this.copy(cx)))
            .on_action(cx.listener(|this, _: &SelectAll, _, cx| this.select_all(cx)))
            .on_action(cx.listener(|this, _: &crate::FindInChat, window, cx| {
                this.find(window, cx);
            }))
            .on_key_down(cx.listener(Self::key))
            .children(open.map(|pages| self.bar(pages, cx)))
            .children(
                open.and_then(|pages| pages.search.as_ref())
                    .map(|search| self.search_bar(search, cx)),
            )
            .child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::{GAP, PageSize, Sheet, Spot, part};

    #[test]
    fn only_pages_in_the_window_are_shown() {
        let page = PageSize {
            width: 100.,
            height: 200.,
        };
        let sheet = Sheet::new(&[page; 400]);
        assert_eq!(sheet.height, GAP + 400. * (200. + GAP));
        assert_eq!(sheet.between(0., 150.), 0..1);
        assert_eq!(sheet.between(205., 600.), 0..3);
        // The gap above the second page: the first one is gone.
        assert_eq!(sheet.between(212., 300.), 1..2);
        assert_eq!(sheet.between(1e9, 2e9), 400..400);
        assert_eq!(sheet.at(-5.), 0);
        assert_eq!(sheet.at(f32::MAX), 399);
    }

    #[test]
    fn a_selection_covers_whole_pages_between_its_ends() {
        let spot = |page, at| Spot { page, at };
        // Dragged upwards.
        let selected = (spot(3, 4), spot(1, 6));
        assert_eq!(part(selected, 0, 10), 0..0);
        assert_eq!(part(selected, 1, 10), 6..10);
        assert_eq!(part(selected, 2, 10), 0..10);
        assert_eq!(part(selected, 3, 10), 0..4);
        assert_eq!(part((spot(0, 0), spot(0, usize::MAX)), 0, 10), 0..10);
    }
}
