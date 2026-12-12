use super::*;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::Textarea,
    message_scroller::MessageScroller,
    text::TextView,
    v_flex,
};
use gpui_kit::{assets::IconName as Glyph, prelude::FluentBuilder as _};

const WIDTH: f32 = 710.;

/// One tool-permission question with a button per option offered by the agent.
fn permission_card(
    asked: &Asked,
    place: (usize, usize, usize),
    view: WeakEntity<Workspace>,
    cx: &App,
) -> AnyElement {
    let t = cx.theme();
    let (key, turn, card) = place;
    let (icon, color, status) = match (&asked.choice, asked.done) {
        (None, false) => (
            Glyph::CircleAlert,
            t.warning,
            "Agent prosi o zgodę".to_owned(),
        ),
        (None, true) => (Glyph::Ban, t.muted_foreground, "Anulowano".to_owned()),
        (Some((label, allows)), done) => (
            if *allows {
                Glyph::CircleCheck
            } else {
                Glyph::Ban
            },
            if *allows {
                t.success
            } else {
                t.muted_foreground
            },
            format!("{}: {label}", if done { "Wybrano" } else { "Wysyłanie" }),
        ),
    };
    let buttons = asked.options.iter().enumerate().map(|(i, option)| {
        let view = view.clone();
        let button = Button::new(("permission", (key * 1_000 + turn) * 1_000 + card * 50 + i))
            .small()
            .label(option.label.clone())
            .on_click(move |_, _, cx| {
                let _ = view.update(cx, |this, cx| {
                    if let Some(chat) = this.chats.iter_mut().find(|c| c.key == key) {
                        chat.answer(turn, card, i, cx);
                        cx.notify();
                    }
                });
            });
        if option.kind == bc_engine::PermissionKind::AllowOnce {
            button.primary()
        } else {
            button.outline()
        }
    });
    v_flex()
        .w_full()
        .gap_2()
        .rounded_lg()
        .border_1()
        .border_color(if asked.waiting() { t.warning } else { t.border })
        .bg(t.secondary)
        .p_3()
        .child(
            h_flex()
                .gap_2()
                .text_sm()
                .text_color(color)
                .child(Icon::new(icon).small())
                .child(status),
        )
        .child(
            div()
                .text_sm()
                .font_family(cx.theme().mono_font_family.clone())
                .child(asked.title.clone()),
        )
        .when(asked.waiting(), |s| {
            s.child(h_flex().flex_wrap().gap_2().children(buttons))
        })
        .into_any_element()
}

fn logo(size: f32, cx: &App) -> impl IntoElement {
    svg()
        .path("brand.svg")
        .size(px(size))
        .text_color(cx.theme().primary)
}

impl Workspace {
    fn sidebar(&self, cx: &Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        let dark = t.mode.is_dark();
        let (shortcut, folder_shortcut) = if cfg!(target_os = "macos") {
            ("⌘ N", "⌘ O")
        } else {
            ("Ctrl N", "Ctrl O")
        };
        v_flex()
            .w(px(234.))
            .h_full()
            .flex_shrink_0()
            .bg(t.sidebar)
            .border_r_1()
            .border_color(t.border)
            .p_3()
            .gap_3()
            .child(
                h_flex()
                    .id("new")
                    .mt_1()
                    .p_2()
                    .gap_2()
                    .rounded_md()
                    .bg(t.secondary)
                    .border_1()
                    .border_color(t.border)
                    .cursor_pointer()
                    .hover(|s| s.bg(t.secondary_hover))
                    .child(Icon::new(Glyph::SquarePen).small().text_color(t.primary))
                    .child(div().flex_1().text_sm().child("Nowa rozmowa"))
                    .child(
                        div()
                            .text_xs()
                            .text_color(t.muted_foreground)
                            .child(shortcut),
                    )
                    .on_click(cx.listener(|this, _, w, cx| this.new_chat(w, cx))),
            )
            .child(
                h_flex()
                    .id("open-folder")
                    .p_2()
                    .gap_2()
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|s| s.bg(t.secondary_hover))
                    .child(
                        Icon::new(Glyph::FolderOpen)
                            .small()
                            .text_color(t.muted_foreground),
                    )
                    .child(div().flex_1().text_sm().child("Otwórz folder…"))
                    .child(
                        div()
                            .text_xs()
                            .text_color(t.muted_foreground)
                            .child(folder_shortcut),
                    )
                    .on_click(cx.listener(|this, _, w, cx| this.open_folder(w, cx))),
            )
            .child(
                div()
                    .px_2()
                    .mt_3()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.muted_foreground)
                    .child("Rozmowy"),
            )
            .child(
                v_flex()
                    .id("chats")
                    .flex_1()
                    .min_h_0()
                    .gap_1()
                    .overflow_y_scroll()
                    .children(self.chats.iter().enumerate().rev().map(|(i, chat)| {
                        let selected = i == self.active;
                        h_flex()
                            .id(("chat", chat.key))
                            .w_full()
                            .p_2()
                            .gap_2()
                            .rounded_md()
                            .cursor_pointer()
                            .when(selected, |s| s.bg(t.accent))
                            .when(!selected, |s| s.hover(|s| s.bg(t.secondary_hover)))
                            .child(Icon::new(Glyph::MessageSquare).small().text_color(
                                if selected {
                                    t.primary
                                } else {
                                    t.muted_foreground
                                },
                            ))
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .child(div().w_full().truncate().text_sm().child(chat.title()))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(t.muted_foreground)
                                            .truncate()
                                            .child(match chat.folder_name() {
                                                Some(folder) => {
                                                    format!("{} · {folder}", chat.profile.name)
                                                }
                                                None => chat.profile.name.to_owned(),
                                            }),
                                    ),
                            )
                            .when(chat.busy(), |s| {
                                s.child(div().rounded_full().size(px(7.)).bg(t.primary))
                            })
                            .when(
                                selected
                                    && !chat.busy()
                                    && (chat.started() || self.chats.len() > 1),
                                |s| {
                                    s.child(
                                        Button::new(("close", chat.key))
                                            .ghost()
                                            .xsmall()
                                            .icon(Icon::new(Glyph::X))
                                            .tooltip("Archiwizuj rozmowę")
                                            .on_click(cx.listener(move |this, _, w, cx| {
                                                cx.stop_propagation();
                                                this.close(i, w, cx);
                                            })),
                                    )
                                },
                            )
                            .on_click(cx.listener(move |this, _, w, cx| this.show(i, w, cx)))
                    })),
            )
            .child(
                h_flex()
                    .id("theme")
                    .gap_2()
                    .p_2()
                    .text_sm()
                    .cursor_pointer()
                    .rounded_md()
                    .hover(|s| s.bg(t.secondary_hover))
                    .child(
                        Icon::new(if dark { Glyph::Sun } else { Glyph::Moon })
                            .small()
                            .text_color(t.muted_foreground),
                    )
                    .child(if dark { "Jasny motyw" } else { "Ciemny motyw" })
                    .on_click(cx.listener(move |_, _, _, cx| {
                        theme::apply(!dark, cx);
                        cx.notify();
                    })),
            )
    }

    fn composer(&self, cx: &Context<Self>) -> impl IntoElement {
        let chat = &self.chats[self.active];
        let t = cx.theme();
        let busy = chat.busy();
        let enabled = busy || !self.input.read(cx).value().trim().is_empty();
        let send_color = if busy { t.danger } else { t.primary };
        v_flex()
            .w_full()
            .max_w(px(WIDTH))
            .px_6()
            .gap_2()
            .child(
                v_flex()
                    .w_full()
                    .p_3()
                    .gap_3()
                    .rounded(px(15.))
                    .border_1()
                    .border_color(t.primary.opacity(0.42))
                    .bg(t.secondary)
                    .shadow_md()
                    .child(Textarea::new(&self.input).appearance(false))
                    .child(
                        h_flex()
                            .w_full()
                            .gap_1()
                            .when(!chat.started(), |row| {
                                row.children(self.profiles.iter().enumerate().map(
                                    |(index, profile)| {
                                        let selected = profile.name == chat.profile.name;
                                        h_flex()
                                            .id(("agent", index))
                                            .gap_1p5()
                                            .py_1p5()
                                            .px_2()
                                            .rounded_md()
                                            .cursor_pointer()
                                            .text_sm()
                                            .text_color(if selected {
                                                t.primary
                                            } else {
                                                t.muted_foreground
                                            })
                                            .when(selected, |s| s.bg(t.accent))
                                            .hover(|s| s.bg(t.secondary_hover))
                                            .child(
                                                Icon::new(if selected {
                                                    Glyph::CircleCheck
                                                } else {
                                                    Glyph::Circle
                                                })
                                                .xsmall(),
                                            )
                                            .child(profile.name)
                                            .on_click(cx.listener(move |this, _, w, cx| {
                                                this.chats[this.active].profile =
                                                    this.profiles[index];
                                                this.input.update(cx, |s, cx| s.focus(w, cx));
                                                cx.notify();
                                            }))
                                    },
                                ))
                            })
                            .when(chat.started(), |row| {
                                row.child(
                                    div()
                                        .px_2()
                                        .text_sm()
                                        .text_color(t.primary)
                                        .child(chat.profile.name),
                                )
                            })
                            .child(div().flex_1())
                            .child(
                                h_flex()
                                    .id("submit")
                                    .justify_center()
                                    .rounded_lg()
                                    .size(px(34.))
                                    .bg(if enabled { send_color } else { t.border })
                                    .text_color(if enabled {
                                        t.primary_foreground
                                    } else {
                                        t.muted_foreground
                                    })
                                    .when(enabled, |s| {
                                        s.cursor_pointer().hover(|s| s.opacity(0.85))
                                    })
                                    .child(Icon::new(if busy {
                                        Glyph::Square
                                    } else {
                                        Glyph::ArrowUp
                                    }))
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        if busy {
                                            this.chats[this.active].stop(cx);
                                            cx.notify();
                                        } else {
                                            this.send(w, cx);
                                        }
                                    })),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .px_1()
                    .text_xs()
                    .text_color(t.muted_foreground)
                    .child(if busy {
                        "Kliknij kwadrat, aby zatrzymać"
                    } else {
                        "Enter wysyła wiadomość"
                    })
                    .child("Shift + Enter dodaje wiersz"),
            )
    }

    fn transcript(&self, cx: &Context<Self>) -> AnyElement {
        let chat = &self.chats[self.active];
        let key = chat.key;
        let view = cx.weak_entity();
        MessageScroller::new(("turns", key), chat.scroll.clone(), move |ix, _, cx| {
            let Some(view) = view.upgrade() else {
                return div().into_any_element();
            };
            let Some(chat) = view.read(cx).chats.iter().find(|c| c.key == key) else {
                return div().into_any_element();
            };
            let Some(turn) = chat.turns.get(ix) else {
                return div().into_any_element();
            };
            let t = cx.theme();
            let plain = turn.plain.clone();
            let pending = chat.busy() && ix + 1 == chat.turns.len() && plain.is_empty();
            div()
                .w_full()
                .flex()
                .justify_center()
                .child(
                    v_flex()
                        .w_full()
                        .max_w(px(WIDTH))
                        .px_6()
                        .py_4()
                        .gap_3()
                        .child(
                            v_flex()
                                .self_end()
                                .max_w(relative(0.9))
                                .rounded_lg()
                                .bg(t.secondary)
                                .py_2()
                                .px_3()
                                .child(
                                    TextView::markdown(("question", ix), turn.question.clone())
                                        .selectable(true),
                                ),
                        )
                        .child(
                            h_flex()
                                .gap_2()
                                .child(logo(19., cx))
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(chat.profile.name),
                                )
                                .when(!plain.is_empty(), |s| {
                                    s.child(
                                        Button::new(("copy", ix))
                                            .ghost()
                                            .xsmall()
                                            .icon(Icon::new(Glyph::Copy))
                                            .tooltip("Kopiuj odpowiedź")
                                            .on_click(move |_, _, cx| {
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    plain.clone(),
                                                ))
                                            }),
                                    )
                                }),
                        )
                        .when(turn.fresh_session, |s| {
                            s.child(div().text_xs().text_color(t.muted_foreground).child(
                                "Nowa sesja agenta: nie zna wcześniejszych wiadomości z tej rozmowy.",
                            ))
                        })
                        .when(pending, |s| {
                            s.child(div().text_color(t.muted_foreground).child(chat.status()))
                        })
                        .child(TextView::new(&turn.answer).stream_fade(true))
                        .children(turn.permissions.iter().enumerate().map(|(card, asked)| {
                            permission_card(asked, (key, ix, card), view.downgrade(), cx)
                        }))
                        .when_some(turn.notice.clone(), |s, text| {
                            s.child(div().text_sm().text_color(t.muted_foreground).child(text))
                        }),
                )
                .into_any_element()
        })
        .with_jump_button_label("Na dół")
        .size_full()
        .into_any_element()
    }
}

impl Render for Workspace {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let chat = &self.chats[self.active];
        let empty = !chat.started();
        let t = cx.theme();
        let loading = match &chat.history {
            History::NotLoaded | History::Loading(_) => Some("Wczytywanie rozmowy…".to_owned()),
            History::Failed(error) => Some(error.clone()),
            History::Ready => None,
        };
        v_flex()
            .size_full()
            .bg(t.background)
            .text_color(t.foreground)
            .on_action(cx.listener(|this, _: &NewChat, w, cx| this.new_chat(w, cx)))
            .on_action(cx.listener(|this, _: &OpenFolder, w, cx| this.open_folder(w, cx)))
            .child(
                TitleBar::new().child(
                    h_flex().gap_2().child(logo(22., cx)).child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Better Code"),
                    ),
                ),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(self.sidebar(cx))
                    .child(
                        v_flex()
                            .flex_1()
                            .h_full()
                            .min_w_0()
                            .items_center()
                            .child(
                                h_flex()
                                    .w_full()
                                    .h(px(50.))
                                    .flex_shrink_0()
                                    .px_5()
                                    .gap_2()
                                    .text_sm()
                                    .text_color(t.muted_foreground)
                                    .child(
                                        Icon::new(if chat.project.is_some() {
                                            Glyph::Folder
                                        } else {
                                            Glyph::MessageSquare
                                        })
                                        .small(),
                                    )
                                    .child(div().truncate().child(match &chat.project {
                                        Some(path) => path.display().to_string(),
                                        None => "Rozmowa bez projektu".to_owned(),
                                    }))
                                    .when_some(chat.model.clone(), |s, model| {
                                        s.child(div().truncate().child(format!("·  {model}")))
                                    })
                                    .child(div().flex_1())
                                    .when(chat.session.is_some(), |s| {
                                        s.child(div().size(px(7.)).rounded_full().bg(
                                            if chat.error.is_some() {
                                                t.danger
                                            } else if chat.busy() {
                                                t.primary
                                            } else {
                                                t.success
                                            },
                                        ))
                                        .child(chat.status())
                                    }),
                            )
                            .when(empty, |s| {
                                s.child(div().flex_1())
                                    .child(logo(58., cx))
                                    .child(
                                        div()
                                            .mt_3()
                                            .mb_2()
                                            .text_size(px(29.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child("Od czego zaczynamy?"),
                                    )
                                    .child(
                                        div()
                                            .mb_6()
                                            .text_sm()
                                            .text_color(t.muted_foreground)
                                            .child("Wybierz agenta i napisz pierwszą wiadomość."),
                                    )
                            })
                            .when_some(self.warning.clone(), |s, warning| {
                                s.child(
                                    div()
                                        .max_w(px(WIDTH))
                                        .w_full()
                                        .px_6()
                                        .pb_2()
                                        .text_sm()
                                        .text_color(t.warning)
                                        .child(warning),
                                )
                            })
                            .when(!empty, |s| match loading.clone() {
                                Some(text) => s.child(
                                    v_flex()
                                        .flex_1()
                                        .justify_center()
                                        .text_sm()
                                        .text_color(t.muted_foreground)
                                        .child(text),
                                ),
                                None => s.child(
                                    div().flex_1().min_h_0().w_full().child(self.transcript(cx)),
                                ),
                            })
                            .when_some(chat.error.clone(), |s, error| {
                                s.child(
                                    v_flex()
                                        .max_w(px(WIDTH))
                                        .w_full()
                                        .px_6()
                                        .pb_3()
                                        .gap_1()
                                        .text_sm()
                                        .child(div().text_color(t.danger).child(error))
                                        .child(div().text_color(t.muted_foreground).child(
                                            "Następna wiadomość uruchomi nową sesję agenta.",
                                        )),
                                )
                            })
                            .child(self.composer(cx))
                            .when(empty, |s| s.child(div().flex_1()))
                            .child(div().h(px(24.)).flex_shrink_0()),
                    ),
            )
    }
}
