//! A document owns its preview. No global, path-keyed image cache.
use super::*;
use bc_engine::PreviewImage;
use image::{Delay, Frame, RgbaImage};
use std::{cell::Cell, sync::Arc, time::Duration};

pub(crate) struct FilePreview {
    image: Arc<RenderImage>,
    info: String,
    size: (f32, f32),
    viewport: Rc<Cell<(f32, f32)>>,
    zoom: Option<f32>,
    offset: (f32, f32),
    drag: Option<Point<Pixels>>,
    frame: usize,
    #[cfg(feature = "visual-test")]
    pub(crate) advanced: bool,
    _animation: Option<Task<()>>,
}

fn fit((w, h): (f32, f32), (iw, ih): (f32, f32)) -> f32 {
    (w / iw).min(h / ih).min(1.)
}
fn clamp(value: f32, extent: f32, viewport: f32) -> f32 {
    let bound = ((extent - viewport) * 0.5).max(0.);
    value.clamp(-bound, bound)
}

impl FilePreview {
    pub(crate) fn new(data: PreviewImage, cx: &mut Context<Self>) -> Self {
        let PreviewImage {
            width,
            height,
            bytes,
            frames,
            ..
        } = data;
        let frames = frames
            .into_iter()
            .map(|f| {
                Frame::from_parts(
                    RgbaImage::from_raw(width, height, f.bgra).expect("validated dimensions"),
                    0,
                    0,
                    Delay::from_numer_denom_ms(f.delay_ms, 1),
                )
            })
            .collect::<Vec<_>>();
        let image = Arc::new(RenderImage::new(frames));
        cx.on_release(|this, cx| cx.drop_image(this.image.clone(), None))
            .detach();
        let animation = (image.frame_count() > 1).then(|| {
            cx.spawn(async move |view, cx| {
                loop {
                    let Ok(delay) =
                        view.read_with(cx, |this, _| Duration::from(this.image.delay(this.frame)))
                    else {
                        break;
                    };
                    cx.background_executor().timer(delay).await;
                    if view
                        .update(cx, |this, cx| {
                            #[cfg(feature = "visual-test")]
                            {
                                this.advanced = true;
                            }
                            this.frame = (this.frame + 1) % this.image.frame_count();
                            cx.notify();
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
        });
        Self {
            image,
            info: format!(
                "{width} × {height}   ·   {}",
                crate::attachments::size_label(bytes)
            ),
            size: (width as f32, height as f32),
            viewport: Rc::default(),
            zoom: None,
            offset: (0., 0.),
            drag: None,
            frame: 0,
            #[cfg(feature = "visual-test")]
            advanced: false,
            _animation: animation,
        }
    }

    fn scale(&self) -> f32 {
        self.zoom
            .unwrap_or_else(|| fit(self.viewport.get(), self.size))
    }
    fn pan(&mut self, dx: f32, dy: f32) {
        let zoom = self.scale();
        let (w, h) = self.viewport.get();
        self.offset = (
            clamp(self.offset.0 + dx, self.size.0 * zoom, w),
            clamp(self.offset.1 + dy, self.size.1 * zoom, h),
        );
    }
    fn magnify(&mut self, factor: f32, cx: &mut Context<Self>) {
        let old = self.scale().max(0.001);
        let new = (old * factor).clamp(0.01, 32.);
        self.zoom = Some(new);
        self.offset = (self.offset.0 * new / old, self.offset.1 * new / old);
        self.pan(0., 0.);
        cx.notify();
    }
}

impl Render for FilePreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let image = self.image.clone();
        let (size_px, zoom, offset, frame) = (self.size, self.zoom, self.offset, self.frame);
        let viewport = self.viewport.clone();
        let picture = canvas(
            |_, _, _| {},
            move |bounds, _, w, _| {
                let (width, height) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                viewport.set((width, height));
                let scale = zoom.unwrap_or_else(|| fit((width, height), size_px));
                let (iw, ih) = (size_px.0 * scale, size_px.1 * scale);
                let origin = bounds.origin
                    + point(
                        px((width - iw) * 0.5 + clamp(offset.0, iw, width)),
                        px((height - ih) * 0.5 + clamp(offset.1, ih, height)),
                    );
                let dest = Bounds::new(origin, size(px(iw), px(ih)));
                let visible = bounds.intersect(&dest);
                if visible.size.width <= px(0.) || visible.size.height <= px(0.) {
                    return;
                }
                w.paint_quad(fill(visible, rgb(0xe4e4e6)));
                let tile = px(12.);
                let mut y = visible.top();
                let mut odd = false;
                while y < visible.bottom() {
                    let mut x = visible.left() + if odd { tile } else { px(0.) };
                    while x < visible.right() {
                        let rect = Bounds::new(point(x, y), size(tile, tile)).intersect(&visible);
                        w.paint_quad(fill(rect, rgb(0xcacacf)));
                        x += tile * 2.;
                    }
                    y += tile;
                    odd = !odd;
                }
                let _ = w.paint_image(visible, dest, Default::default(), image, frame, false);
            },
        );
        let p = palette(cx);
        let zoom_button = |id: &'static str, label: &'static str, factor: f32| {
            Button::new(id)
                .ghost()
                .xsmall()
                .label(label)
                .on_click(cx.listener(move |this, _, _, cx| this.magnify(factor, cx)))
        };
        v_flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .gap_1()
            .child(
                h_flex()
                    .w_full()
                    .gap_1()
                    .justify_center()
                    .child(zoom_button("zoom-out", "−", 0.8))
                    .child(
                        Button::new("actual")
                            .ghost()
                            .xsmall()
                            .label("100%")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.zoom = Some(1.);
                                this.offset = (0., 0.);
                                cx.notify();
                            })),
                    )
                    .child(zoom_button("zoom-in", "+", 1.25))
                    .child(
                        Button::new("fit")
                            .ghost()
                            .xsmall()
                            .label(t::image_fit())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.zoom = None;
                                this.offset = (0., 0.);
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .id("picture")
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .cursor_move()
                    .on_scroll(cx.listener(|this, e: &ScrollEvent, _, cx| {
                        if e.modifiers.control || e.modifiers.platform {
                            let dy = f32::from(e.delta.pixel_delta(px(24.)).y);
                            this.magnify((dy * 0.008).clamp(-0.5, 0.5).exp(), cx);
                            cx.stop_propagation();
                        }
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, e: &MouseDownEvent, _, _| this.drag = Some(e.position)),
                    )
                    .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                        if e.pressed_button != Some(MouseButton::Left) {
                            this.drag = None;
                        }
                        if let Some(start) = this.drag {
                            let d = e.position - start;
                            this.pan(d.x.into(), d.y.into());
                            this.drag = Some(e.position);
                            cx.notify();
                        }
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _, _, _| this.drag = None),
                    )
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(|this, _, _, _| this.drag = None),
                    )
                    .child(picture.absolute().size_full()),
            )
            .child(
                h_flex()
                    .justify_between()
                    .px_1()
                    .text_xs()
                    .text_color(p.text_muted)
                    .child(self.info.clone())
                    .when_some(self.zoom, |s, z| s.child(format!("{:.0}%", z * 100.))),
            )
    }
}

#[cfg(feature = "visual-test")]
pub(crate) fn probe_zoom(view: &Entity<FilePreview>, window: &mut Window, cx: &mut App) {
    let size = window.viewport_size();
    let position = point(size.width - px(110.), size.height * 0.5);
    let modifiers = Modifiers {
        control: true,
        ..Default::default()
    };
    let before = view.read(cx).scale();
    window.dispatch_event(
        PlatformInput::Scroll(ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(0.), px(60.))),
            modifiers,
            touch_phase: TouchPhase::Moved,
            source: Default::default(),
        }),
        cx,
    );
    window.refresh();
    window.draw(cx).clear(cx);
    assert!(view.read(cx).scale() > before);
    window.dispatch_event(
        PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position,
            modifiers,
            click_count: 1,
            first_mouse: false,
        }),
        cx,
    );
    window.dispatch_event(
        PlatformInput::MouseMove(MouseMoveEvent {
            position: position - point(px(24.), px(12.)),
            pressed_button: Some(MouseButton::Left),
            modifiers,
        }),
        cx,
    );
    assert_ne!(view.read(cx).offset, (0., 0.));
}

#[cfg(test)]
mod tests {
    use super::{clamp, fit};
    #[test]
    fn small_images_keep_their_size_and_large_ones_stay_reachable() {
        assert_eq!(fit((200., 150.), (12., 20.)), 1.);
        assert_eq!(fit((200., 150.), (400., 100.)), 0.5);
        assert_eq!(clamp(999., 400., 200.), 100.);
        assert_eq!(clamp(-999., 50., 100.), 0.);
    }
}
