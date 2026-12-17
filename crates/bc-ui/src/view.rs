//! Layout modelled on T3 Code: black canvas, quiet sidebar grouped by project,
//! right-aligned user bubbles, plain assistant text and a floating composer card.
use super::*;
use crate::activity::{acts, permission_card, thought_row, tool_row};
use crate::identity::{agent_label, agent_mark, model_mark, project_mark};
use crate::queue::held_mark;
use crate::theme::{Palette, palette};
use bc_i18n::ui as t;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Enter, Escape, IndentInline, Input, MoveDown, MoveUp, Textarea},
    menu::ContextMenuExt as _,
    message_scroller::MessageScroller,
    popover::Popover,
    tooltip::Tooltip,
    v_flex,
};
use gpui_kit::{
    assets::IconName as Glyph,
    base::{Selectable as _, SelectableText},
    prelude::FluentBuilder as _,
};

/// Width of the conversation column (T3: max-w-3xl).
pub(super) const COLUMN: f32 = 768.;
pub(super) const SIDEBAR: f32 = 272.;
/// Below this the header of the conversation shows only what fits.
const NARROW: f32 = 480.;

fn logo() -> impl IntoElement {
    static MARK: std::sync::OnceLock<std::sync::Arc<Image>> = std::sync::OnceLock::new();
    img(MARK
        .get_or_init(|| std::sync::Arc::new(Image::from_bytes(ImageFormat::Png, APP_ICON.to_vec())))
        .clone())
    .size(px(22.))
    .flex_shrink_0()
}

/// Quiet text-and-icon row used for sidebar actions.
fn action_row(
    id: &'static str,
    icon: Glyph,
    label: &'static str,
    hint: &'static str,
    p: &Palette,
) -> Stateful<Div> {
    h_flex()
        .id(id)
        .h(px(32.))
        .px_2()
        .gap_2()
        .rounded(px(8.))
        .cursor_pointer()
        .text_sm()
        .text_color(p.text)
        .hover(|s| s.bg(p.row_hover))
        .child(Icon::new(icon).small().text_color(p.text_muted))
        .child(div().flex_1().child(label))
        .child(div().text_xs().text_color(p.secondary_label).child(hint))
}

impl Workspace {
    fn sidebar(&self, cx: &Context<Self>) -> impl IntoElement {
        let p = palette(cx).clone();
        let (new_hint, open_hint, search_hint, settings_hint) = if cfg!(target_os = "macos") {
            ("⌘N", "⌘O", "⌘K", "⌘,")
        } else {
            ("Ctrl+N", "Ctrl+O", "Ctrl+K", "Ctrl+,")
        };
        // Groups in order of their most recent chat; chats newest first.
        let mut groups: Vec<(Option<PathBuf>, Vec<usize>)> = Vec::new();
        let mut pinned: Vec<usize> = Vec::new();
        for i in (0..self.chats.len()).rev() {
            if self.chats[i].pinned.is_some() {
                pinned.push(i);
                continue;
            }
            let project = self.chats[i].project.clone();
            match groups.iter_mut().find(|(key, _)| *key == project) {
                Some((_, members)) => members.push(i),
                None => groups.push((project, vec![i])),
            }
        }
        pinned.sort_by_key(|&i| self.chats[i].pinned);
        let pinned = (!pinned.is_empty()).then(|| {
            v_flex()
                .gap_px()
                .child(
                    h_flex()
                        .h(px(32.))
                        .px_1p5()
                        .gap_1p5()
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.text.opacity(0.9))
                        .child(Icon::new(Glyph::Pin).small().text_color(p.secondary_label))
                        .child(t::pinned_chats()),
                )
                .children(pinned.into_iter().map(|i| self.thread_row(i, &p, cx)))
        });
        let group = |(index, (project, members)): (usize, (Option<PathBuf>, Vec<usize>))| {
            let collapsed = self.collapsed.contains(&project);
            let count = members.len();
            // Folded chats cannot show their own marks.
            let held: usize = members
                .iter()
                .filter_map(|&i| self.chats[i].held())
                .map(|(messages, _)| messages)
                .sum();
            let name = project.as_ref().map_or_else(
                || t::chats().to_owned(),
                |path| {
                    path.file_name().map_or_else(
                        || path.display().to_string(),
                        |n| n.to_string_lossy().into(),
                    )
                },
            );
            let mark = match &project {
                Some(path) => self.project_mark(path, &name, 20., cx),
                None => h_flex()
                    .size(px(20.))
                    .flex_shrink_0()
                    .justify_center()
                    .child(Icon::new(Glyph::MessageSquare).small())
                    .into_any_element(),
            };
            let key = project.clone();
            v_flex()
                .gap_px()
                .child(
                    h_flex()
                        .id(("group", index))
                        .h(px(32.))
                        .px_1p5()
                        .gap_1p5()
                        .rounded(px(8.))
                        .cursor_pointer()
                        .hover(|s| s.bg(p.row_hover))
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.text.opacity(0.9))
                        .child(
                            Icon::new(if collapsed {
                                Glyph::ChevronRight
                            } else {
                                Glyph::ChevronDown
                            })
                            .size_3p5()
                            .text_color(p.secondary_label),
                        )
                        .child(mark)
                        .child(div().flex_1().min_w_0().truncate().child(name))
                        .when(collapsed && held > 0, |s| {
                            let hint = t::held_messages().to_owned();
                            s.child(held_mark(("held-group", index), held, hint, &p))
                        })
                        .when(collapsed, |s| {
                            s.child(
                                div()
                                    .flex_shrink_0()
                                    .px_1p5()
                                    .rounded(px(6.))
                                    .bg(p.control)
                                    .text_xs()
                                    .font_weight(FontWeight::NORMAL)
                                    .text_color(p.secondary_label)
                                    .child(count.to_string()),
                            )
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !this.collapsed.remove(&key) {
                                this.collapsed.insert(key.clone());
                            }
                            cx.notify();
                        })),
                )
                .when(!collapsed, |s| {
                    // Indented under the project with a guide line, as a tree.
                    s.child(
                        v_flex()
                            .ml(px(33.))
                            .pl_1()
                            .gap_px()
                            .border_l_1()
                            .border_color(p.border)
                            .children(members.into_iter().map(|i| self.thread_row(i, &p, cx))),
                    )
                })
        };
        let (theme_icon, theme_hint) = match self.color_mode {
            ColorMode::System => (Glyph::Monitor, t::system_theme()),
            ColorMode::Light => (Glyph::Sun, t::light_theme()),
            ColorMode::Dark => (Glyph::Moon, t::dark_theme()),
        };
        v_flex()
            .w(px(SIDEBAR))
            .h_full()
            .flex_shrink_0()
            .bg(p.sidebar)
            .border_r_1()
            .border_color(p.border)
            .px_2()
            .pt_2()
            .pb_2()
            .gap_px()
            .child(
                action_row("new", Glyph::SquarePen, t::new_chat(), new_hint, &p)
                    .on_click(cx.listener(|this, _, w, cx| this.ask_new_chat(w, cx))),
            )
            .child(
                action_row(
                    "open-folder",
                    Glyph::FolderOpen,
                    t::open_folder(),
                    open_hint,
                    &p,
                )
                .on_click(cx.listener(|this, _, w, cx| this.open_folder(w, cx))),
            )
            .child(
                action_row(
                    "search",
                    Glyph::Search,
                    t::search_everywhere(),
                    search_hint,
                    &p,
                )
                .on_click(cx.listener(|this, _, w, cx| this.toggle_jump(w, cx))),
            )
            .child(
                v_flex()
                    .id("chats")
                    .mt_3()
                    .flex_1()
                    .min_h_0()
                    .gap_3()
                    .overflow_y_scroll()
                    .children(pinned)
                    .children(groups.into_iter().enumerate().map(group)),
            )
            .children(self.update_pill(cx))
            .child(
                h_flex()
                    .gap_1()
                    .child(
                        action_row(
                            "settings",
                            Glyph::Settings,
                            t::settings(),
                            settings_hint,
                            &p,
                        )
                        .flex_1()
                        .when(self.settings_open, |s| s.bg(p.row_selected))
                        .on_click(cx.listener(|this, _, _, cx| this.open_settings(None, cx))),
                    )
                    .child(
                        Button::new("theme")
                            .ghost()
                            .small()
                            .icon(Icon::new(theme_icon))
                            .tooltip(theme_hint)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.next_color_mode(window, cx);
                            })),
                    ),
            )
    }

    fn thread_row(&self, i: usize, p: &Palette, cx: &Context<Self>) -> impl IntoElement {
        let chat = &self.chats[i];
        let selected = i == self.active;
        let can_close = self.can_close(i);
        let key = chat.key;
        let view = cx.weak_entity();
        let group: SharedString = format!("thread-{}", chat.key).into();
        h_flex()
            .id(("chat", chat.key))
            .group(group.clone())
            .h(px(32.))
            .pl_2()
            .pr_2()
            .gap_2()
            .rounded(px(8.))
            .cursor_pointer()
            .text_sm()
            .text_color(if selected {
                p.text
            } else {
                p.text.opacity(0.85)
            })
            .when(selected, |s| s.bg(p.row_selected))
            .hover(|s| s.bg(p.row_hover))
            .child(
                h_flex()
                    .w(px(20.))
                    .flex_shrink_0()
                    .justify_center()
                    .child(model_mark(chat.profile.name, chat.model(), 14., p)),
            )
            .child(self.name_input(key, cx).unwrap_or_else(|| {
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(chat.title())
                    .into_any_element()
            }))
            // Away from its project in the list.
            .when_some(
                chat.folder_name().filter(|_| chat.pinned.is_some()),
                |s, folder| {
                    s.child(
                        div()
                            .flex_shrink_0()
                            .max_w(px(80.))
                            .truncate()
                            .text_xs()
                            .text_color(p.secondary_label)
                            .child(folder),
                    )
                },
            )
            .when(!selected && chat.has_draft(), |s| {
                s.child(
                    div()
                        .id(("draft", chat.key))
                        .flex_shrink_0()
                        .child(
                            Icon::new(Glyph::Pencil)
                                .xsmall()
                                .text_color(p.secondary_label),
                        )
                        .tooltip(|window, cx| Tooltip::new(t::draft()).build(window, cx)),
                )
            })
            .when_some(chat.held(), |s, (count, reason)| {
                let hint = t::queue_paused_reason(reason);
                s.child(held_mark(("held", chat.key), count, hint, p))
            })
            .child(
                h_flex()
                    .relative()
                    .flex_shrink_0()
                    .min_w(px(22.))
                    .h_full()
                    .justify_end()
                    .when(chat.working(), |s| {
                        let color = if chat.waiting_for_user() {
                            p.warning
                        } else {
                            p.accent
                        };
                        s.child(div().size(px(6.)).rounded_full().bg(color))
                    })
                    .when(!chat.working(), |s| {
                        s.child(
                            div()
                                .text_xs()
                                .text_color(p.secondary_label)
                                .when(can_close, |s| {
                                    s.group_hover(group.clone(), |s| s.opacity(0.))
                                })
                                .child(chat.updated_at.map(ago).unwrap_or_default()),
                        )
                    })
                    .when(can_close, |s| {
                        s.child(
                            div()
                                .absolute()
                                .right_0()
                                .opacity(0.)
                                .group_hover(group.clone(), |s| s.opacity(1.))
                                .child(
                                    Button::new(("close", chat.key))
                                        .ghost()
                                        .xsmall()
                                        .icon(Icon::new(Glyph::Archive))
                                        .tooltip(t::archive_chat())
                                        .on_click(cx.listener(move |this, _, w, cx| {
                                            cx.stop_propagation();
                                            this.ask_close(i, w, cx);
                                        })),
                                ),
                        )
                    }),
            )
            .on_click(cx.listener(move |this, _, w, cx| this.ask_show(i, w, cx)))
            .context_menu(move |menu, _, cx| names::menu(menu, &view, key, cx))
    }

    /// The project's icon file or monogram; icon lookups are cached per folder.
    fn project_mark(&self, path: &Path, name: &str, size: f32, cx: &App) -> AnyElement {
        let icon = self
            .project_icons
            .borrow_mut()
            .entry(path.to_path_buf())
            .or_insert_with(|| crate::identity::find_project_icon(path))
            .clone();
        let p = palette(cx);
        project_mark(
            name,
            icon,
            size,
            cx.theme().mono_font_family.clone(),
            p.dark,
        )
    }

    fn header(&self, narrow: bool, cx: &Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let chat = &self.chats[self.active];
        // The names of the subagents need the room.
        let cramped = narrow && self.inside().is_some();
        let dot = if chat.error.is_some() {
            p.error
        } else if chat.waiting_for_user() {
            p.warning
        } else if chat.working() {
            p.accent
        } else {
            p.success
        };
        h_flex()
            .w_full()
            .h(px(48.))
            .flex_shrink_0()
            .px_4()
            .gap_2()
            .border_b_1()
            .border_color(p.border)
            .text_sm()
            .child(
                h_flex()
                    .min_w_0()
                    .gap_2()
                    .text_color(p.text_muted)
                    .child(match (&chat.project, chat.folder_name()) {
                        (Some(path), Some(name)) => self.project_mark(path, &name, 18., cx),
                        _ => Icon::new(Glyph::MessageSquare).small().into_any_element(),
                    })
                    .when(!cramped, |s| {
                        s.child(
                            div().min_w_0().truncate().child(
                                chat.folder_name().unwrap_or_else(|| t::no_project().into()),
                            ),
                        )
                    }),
            )
            .when(!cramped, |s| {
                s.child(div().text_color(p.secondary_label).child("/"))
            })
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .id("chat-title")
                    .map(|s| match self.inside() {
                        None => s.font_weight(FontWeight::MEDIUM).text_color(p.text),
                        Some(_) => s
                            .cursor_pointer()
                            .text_color(p.text_muted)
                            .hover(|s| s.text_color(p.text))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.leave_subagent(window, cx);
                            })),
                    })
                    .child(chat.title()),
            )
            .children(self.subagent_crumbs(narrow, cx))
            .child(div().flex_1())
            // The composer names the model too.
            .when_some(
                chat.model()
                    .filter(|_| !narrow && self.inside().is_none())
                    .map(str::to_owned),
                |s, model| {
                    s.child(
                        h_flex()
                            .flex_shrink_0()
                            .max_w(px(240.))
                            .h(px(24.))
                            .gap_1p5()
                            .px_2()
                            .rounded(px(6.))
                            .bg(p.control)
                            .text_xs()
                            .text_color(p.text_muted)
                            .child(model_mark(chat.profile.name, Some(&model), 12., p))
                            .child(div().truncate().child(match self.effort_label() {
                                Some(effort) => format!("{} · {effort}", self.model_label(&model)),
                                None => self.model_label(&model),
                            })),
                    )
                },
            )
            .when(chat.session.is_some() && !cramped, |s| {
                s.child(
                    h_flex()
                        .flex_shrink_0()
                        .gap_1p5()
                        .text_xs()
                        .text_color(p.text_muted)
                        .child(div().size(px(6.)).rounded_full().bg(dot))
                        .child(chat.status()),
                )
            })
            .child(
                Button::new("toggle-terminal")
                    .ghost()
                    .small()
                    .icon(Icon::new(Glyph::SquareTerminal))
                    .selected(self.terminal_open())
                    .tooltip(if cfg!(target_os = "macos") {
                        t::terminal_mac()
                    } else {
                        t::terminal_ctrl()
                    })
                    .on_click(cx.listener(|this, _, w, cx| this.toggle_terminal(w, cx))),
            )
            .when(self.has_subagents(), |s| {
                s.child(
                    Button::new("toggle-subagents")
                        .ghost()
                        .small()
                        .icon(Icon::new(Glyph::ListTree))
                        .selected(self.listing())
                        .tooltip(t::subagents_panel())
                        .on_click(cx.listener(|this, _, w, cx| this.toggle_subagent_list(w, cx))),
                )
            })
            .child(
                Button::new("toggle-files")
                    .ghost()
                    .small()
                    .icon(Icon::new(Glyph::FolderTree))
                    .selected(self.files_open && self.card().is_none() && !self.listing())
                    .tooltip(if cfg!(target_os = "macos") {
                        t::files_mac()
                    } else {
                        t::files_ctrl()
                    })
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_files(cx))),
            )
            .when(self.device.offered(), |s| {
                s.child(
                    Button::new("toggle-device")
                        .ghost()
                        .small()
                        .icon(Icon::new(Glyph::Smartphone))
                        .selected(self.device.is_open())
                        .tooltip(t::device_tip())
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_device(cx))),
                )
            })
    }

    fn composer(&self, cx: &Context<Self>) -> impl IntoElement {
        let p = palette(cx).clone();
        let chat = &self.chats[self.active];
        let busy = chat.busy();
        let has_text = !self.input.read(cx).value().trim().is_empty();
        let has_content = (has_text || !chat.tray.list.is_empty()) && chat.tray.adding == 0;
        let queues = chat.queues();
        let too_long = bc_engine::attachments::too_long(&self.input.read(cx).value());
        let sendable =
            has_content && too_long.is_none() && self.provider_enabled(chat.profile.name);
        let enabled = busy || (sendable && (queues || chat.settings_editable()));
        let folder = h_flex()
            .id("folder")
            .h(px(28.))
            .px_2p5()
            .gap_1p5()
            .rounded(px(8.))
            .text_xs()
            .font_weight(FontWeight::MEDIUM)
            .text_color(p.text_muted)
            .when(!chat.started(), |s| {
                s.cursor_pointer()
                    .hover(|s| s.bg(p.row_hover).text_color(p.text))
                    .on_click(cx.listener(|this, _, w, cx| this.open_folder(w, cx)))
            })
            .child(match (&chat.project, chat.folder_name()) {
                (Some(path), Some(name)) => self.project_mark(path, &name, 14., cx),
                _ => Icon::new(Glyph::Folder).xsmall().into_any_element(),
            })
            .child(
                div()
                    .max_w(px(180.))
                    .truncate()
                    .child(chat.folder_name().unwrap_or_else(|| t::no_project().into())),
            );
        let settings: Vec<AnyElement> = [Setting::Model, Setting::Effort, Setting::Mode]
            .into_iter()
            .filter_map(|setting| self.setting_picker(setting, cx))
            .collect();
        let send = h_flex()
            .id("submit")
            .justify_center()
            .flex_shrink_0()
            .size(px(32.))
            .rounded_full()
            .bg(if busy {
                p.error
            } else if enabled {
                p.accent
            } else {
                p.control_hover
            })
            .text_color(if enabled {
                p.accent_foreground
            } else {
                p.text_muted
            })
            .when(enabled, |s| s.cursor_pointer().hover(|s| s.opacity(0.9)))
            .when_some(too_long.filter(|_| !busy), |s, count| {
                let hint = t::message_too_long(count, bc_engine::attachments::MAX_MESSAGE_CHARS);
                s.tooltip(move |window, cx| Tooltip::new(hint.clone()).build(window, cx))
            })
            .child(if busy {
                Icon::new(Glyph::Square).xsmall()
            } else {
                Icon::new(Glyph::ArrowUp).small()
            })
            .on_click(cx.listener(move |this, _, w, cx| {
                if busy {
                    this.chats[this.active].stop(cx);
                    cx.notify();
                } else {
                    this.send(w, cx);
                }
            }));
        v_flex().w_full().max_w(px(COLUMN)).px_6().child(
            v_flex()
                .relative()
                .w_full()
                // Before the text moves its cursor or sends the message.
                .capture_action(cx.listener(|this, _: &MoveUp, window, cx| {
                    if this.suggest_move(-1, cx) || this.recall(true, window, cx) {
                        cx.stop_propagation();
                    }
                }))
                .capture_action(cx.listener(|this, _: &MoveDown, window, cx| {
                    if this.suggest_move(1, cx) || this.recall(false, window, cx) {
                        cx.stop_propagation();
                    }
                }))
                .capture_action(cx.listener(|this, enter: &Enter, window, cx| {
                    if !enter.secondary && !enter.shift && this.suggest_take(None, window, cx) {
                        cx.stop_propagation();
                    }
                }))
                .capture_action(cx.listener(|this, _: &IndentInline, window, cx| {
                    if this.suggest_take(None, window, cx) {
                        cx.stop_propagation();
                    }
                }))
                .capture_action(cx.listener(|this, _: &Escape, _, cx| {
                    if this.suggest_dismiss(cx) {
                        cx.stop_propagation();
                    }
                }))
                .children(self.suggest_view(&p, cx))
                .gap_2()
                .rounded(px(16.))
                .border_1()
                .border_color(p.input)
                .bg(p.card)
                .when(!p.dark, |s| s.shadow_sm())
                .children(self.tray_view(&p, cx))
                .children(self.too_long_view(&p, cx))
                .child(
                    // The textarea adds 10px / 8px of its own: 16px to the text.
                    div().px_1p5().pt_1().child({
                        let view = cx.weak_entity();
                        Textarea::new(&self.input)
                            .appearance(false)
                            .on_paste(move |item, _, cx| {
                                view.update(cx, |this, cx| this.paste(item, cx))
                                    .unwrap_or(false)
                            })
                    }),
                )
                .child(
                    h_flex()
                        .w_full()
                        .px_2()
                        .pb_2()
                        .gap_1()
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .flex_wrap()
                                .gap_1()
                                .child(
                                    Button::new("attach")
                                        .ghost()
                                        .small()
                                        .icon(Icon::new(Glyph::Paperclip))
                                        .tooltip(t::attach())
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.choose_files(cx);
                                        })),
                                )
                                .children(settings)
                                .child(folder)
                                .children(self.composer_usage(chat, &p)),
                        )
                        // Stop stays; Enter or this button adds to the queue.
                        .when(busy && sendable, |s| {
                            s.child(
                                Button::new("enqueue")
                                    .outline()
                                    .small()
                                    .label(t::add_to_queue())
                                    .on_click(cx.listener(|this, _, w, cx| this.send(w, cx))),
                            )
                        })
                        .child(send),
                ),
        )
    }

    fn model_label(&self, id: &str) -> String {
        let chat = &self.chats[self.active];
        let listed = self
            .choices(Setting::Model)
            .filter(|list| list.get(id).is_some())
            .or_else(|| self.catalogs.get(chat.profile.name));
        if let Some(list) = listed
            && let Some(choice) = list.get(id)
        {
            return model_name(list, choice).to_owned();
        }
        if let Some(name) = self.saved_name(Setting::Model, id) {
            return name;
        }
        self.default_model
            .as_ref()
            .filter(|m| m.profile == chat.profile.name && m.id == id)
            .map_or_else(|| id.to_owned(), |m| m.label.clone())
    }

    /// The effort beside the model in the header. A level the agent calls
    /// "default" says nothing there; the composer still shows it.
    fn effort_label(&self) -> Option<String> {
        let id = self.chats[self.active]
            .current(Setting::Effort)
            .filter(|id| *id != "default")?;
        Some(match self.choices(Setting::Effort) {
            Some(list) => short_name(list, list.name_of(id)).to_owned(),
            None => self
                .saved_name(Setting::Effort, id)
                .unwrap_or_else(|| id.to_owned()),
        })
    }

    /// The name an earlier session gave this choice of the active chat's agent.
    fn saved_name(&self, setting: Setting, id: &str) -> Option<String> {
        let profile = self.chats[self.active].profile.name.to_owned();
        self.names.get(&(profile, setting, id.to_owned())).cloned()
    }

    /// One of the agent's own settings, named as the agent names its choices.
    /// The model button opens a live session even when the catalog is still empty.
    fn setting_picker(&self, setting: Setting, cx: &Context<Self>) -> Option<AnyElement> {
        let p = palette(cx).clone();
        let chat = &self.chats[self.active];
        let model = setting == Setting::Model;
        let catalog = if model { self.model_chat() } else { chat };
        let list = if model && self.open_menu != Some(setting) {
            None
        } else if model {
            self.model_list()
        } else {
            self.choices(setting)
        }
        .cloned();
        let current = chat.current(setting).map(str::to_owned);
        // Before the session opens (e.g. after a restart) only the saved choice
        // is known. It will be applied, so it must be visible.
        let unlisted = list.is_none() && (!chat.connected() || chat.connecting());
        // A mode without an alternative says nothing; the effort always does.
        let least = if setting == Setting::Effort { 1 } else { 2 };
        if !model
            && !(unlisted && current.is_some())
            && list.as_ref().is_none_or(|l| l.choices.len() < least)
        {
            return None;
        }
        let label = match (&current, &list) {
            (Some(id), _) if model => self.model_label(id),
            (Some(id), Some(list)) => short_name(list, list.name_of(id)).to_owned(),
            (Some(id), None) => self.saved_name(setting, id).unwrap_or_else(|| id.clone()),
            (None, _) => match setting {
                Setting::Mode => t::agent_mode().into(),
                // The agent names its model once a session opens; the logo
                // already says whose it is.
                Setting::Model => t::choose_model().into(),
                Setting::Effort => t::effort().into(),
            },
        };
        let switching = chat.session.as_ref().is_some_and(Session::switching);
        let editable = !chat.busy() && !switching && (model || chat.settings_editable());
        let agent = catalog.profile.name;
        let agent_name = agent_label(agent);
        let icon = match setting {
            Setting::Mode => Icon::new(Glyph::ShieldCheck).xsmall().into_any_element(),
            // The provider's logo stands for its name, also for another
            // vendor's model (Kilo Code). The header shows the vendor's.
            Setting::Model => agent_mark(chat.profile.name, 15., &p),
            Setting::Effort => Icon::new(Glyph::Brain).xsmall().into_any_element(),
        };
        let trigger = Button::new(("setting", setting as usize))
            .ghost()
            .small()
            .h(px(28.))
            .px_2p5()
            .text_xs()
            .text_color(if model { p.text } else { p.text_muted })
            .child(
                h_flex()
                    .gap_1p5()
                    .child(icon)
                    .child(
                        div()
                            .max_w(px(if model { 200. } else { 124. }))
                            .truncate()
                            .child(if switching && !model {
                                t::changing().into()
                            } else {
                                label
                            }),
                    )
                    .child(Icon::new(Glyph::ChevronDown).xsmall()),
            )
            .disabled(!editable)
            .tooltip(match (setting, &list, editable) {
                (_, _, false) => t::between_turns(),
                (Setting::Mode, ..) => t::agent_mode_hint(),
                (Setting::Model, ..) => t::choose_provider_model(),
                (Setting::Effort, ..) if current.as_deref() == Some("default") => {
                    t::effort_by_agent()
                }
                (Setting::Effort, ..) => t::reasoning_effort(),
            });
        if !editable {
            return Some(trigger.into_any_element());
        }
        let view = cx.weak_entity();
        // Disabled providers are not offered (PRV-02).
        let profiles: Vec<Profile> = self
            .profiles
            .iter()
            .copied()
            .filter(|p| self.provider_enabled(p.name))
            .collect();
        let new_thread = chat.started() && chat.profile.name != agent;
        let current = catalog.current(setting).map(str::to_owned);
        let search = (model && list.as_ref().is_some_and(|l| l.choices.len() > 8))
            .then(|| self.model_search.clone());
        let unavailable = if catalog.connecting() {
            t::loading_models(agent_name)
        } else if let Some(error) = &catalog.error {
            t::provider_unreachable(agent_name, error)
        } else if model {
            t::no_model_list(agent_name)
        } else {
            t::loading_settings(agent_name)
        };
        // The saved list stays usable when the agent cannot be reached.
        let offline = catalog
            .error
            .as_ref()
            .filter(|_| model && list.is_some())
            .map(|_| unavailable.clone());
        let mono = cx.theme().mono_font_family.clone();
        Some(
            Popover::new(("setting-menu", setting as usize))
                .anchor(Anchor::BottomLeft)
                .offset(px(6.))
                .open(self.open_menu == Some(setting))
                .on_open_change(cx.listener(move |this, open: &bool, window, cx| {
                    this.toggle_menu(setting, *open, window, cx);
                }))
                .trigger(trigger)
                .content(move |_, window, cx| {
                    let mut menu = v_flex().w(px(if model { 360. } else { 320. })).gap_0p5();
                    if model {
                        let providers = h_flex().w_full().gap_1().pb_1p5().children(
                            profiles
                                .iter()
                                .copied()
                                .enumerate()
                                .map(|(index, profile)| {
                                    let view = view.clone();
                                    let selected = profile.name == agent;
                                    h_flex()
                                        .id(("menu-provider", index))
                                        .flex_1()
                                        .justify_center()
                                        .gap_1p5()
                                        .h(px(32.))
                                        .rounded(px(7.))
                                        .text_xs()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(if selected { p.text } else { p.text_muted })
                                        .when(selected, |s| s.bg(p.control_hover))
                                        .hover(|s| s.bg(p.row_hover).text_color(p.text))
                                        .cursor_pointer()
                                        .child(agent_mark(profile.name, 15., &p))
                                        .child(agent_label(profile.name).to_owned())
                                        .on_click(move |_, window, cx| {
                                            cx.stop_propagation();
                                            let _ = view.update(cx, |this, cx| {
                                                this.open_models(profile, window, cx)
                                            });
                                        })
                                }),
                        );
                        menu = menu.child(providers).when(new_thread, |s| {
                            s.child(
                                div()
                                    .px_2()
                                    .pb_1()
                                    .text_xs()
                                    .text_color(p.text_muted)
                                    .child(t::model_starts_chat()),
                            )
                        });
                    }
                    let Some(list) = list.as_ref().filter(|l| !l.choices.is_empty()) else {
                        return menu.child(
                            div()
                                .id("catalog-status")
                                .max_h(px(120.))
                                .overflow_y_scroll()
                                .p_2()
                                .text_sm()
                                .text_color(p.text_muted)
                                .child(unavailable.clone()),
                        );
                    };
                    let query = search
                        .as_ref()
                        .map(|s| s.read(cx).value().trim().to_lowercase())
                        .unwrap_or_default();
                    let shown: Vec<_> = list
                        .choices
                        .iter()
                        .filter(|c| {
                            query.is_empty()
                                || c.name.to_lowercase().contains(&query)
                                || c.id.to_lowercase().contains(&query)
                        })
                        .collect();
                    let mut rows = Vec::new();
                    let mut group = None;
                    for (i, choice) in shown.iter().enumerate() {
                        if choice.group.is_some() && choice.group != group {
                            group = choice.group.clone();
                            rows.push(
                                div()
                                    .px_2()
                                    .pt_2()
                                    .pb_0p5()
                                    .text_xs()
                                    .text_color(p.secondary_label)
                                    .child(group.clone().unwrap_or_default())
                                    .into_any_element(),
                            );
                        }
                        let selected = current.as_deref() == Some(choice.id.as_str());
                        let id = choice.id.clone();
                        let view = view.clone();
                        rows.push(
                            v_flex()
                                .id(("setting-choice", i))
                                .w_full()
                                .px_2()
                                .py_1p5()
                                .gap_0p5()
                                .rounded(px(6.))
                                .cursor_pointer()
                                .when(selected, |s| s.bg(p.row_selected))
                                .hover(|s| s.bg(p.row_hover))
                                .child(
                                    h_flex()
                                        .gap_2()
                                        .when(setting == Setting::Model, |s| {
                                            s.child(model_mark(agent, Some(&choice.id), 14., &p))
                                        })
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .text_sm()
                                                .font_weight(FontWeight::MEDIUM)
                                                .child(short_name(list, &choice.name).to_owned()),
                                        )
                                        .when(setting != Setting::Model, |s| {
                                            s.child(
                                                div()
                                                    .text_xs()
                                                    .font_family(mono.clone())
                                                    .text_color(p.secondary_label)
                                                    .child(choice.id.clone()),
                                            )
                                        })
                                        .when(selected, |s| {
                                            s.child(
                                                Icon::new(Glyph::Check)
                                                    .xsmall()
                                                    .text_color(p.accent),
                                            )
                                        }),
                                )
                                .when_some(choice.description.clone(), |s, text| {
                                    s.child(div().text_xs().text_color(p.text_muted).child(text))
                                })
                                .on_click(cx.listener(move |state, _, window, cx| {
                                    let id = id.clone();
                                    let _ = view.update(cx, |this, cx| {
                                        this.ask_choose(setting, id, window, cx);
                                    });
                                    state.dismiss(window, cx);
                                }))
                                .into_any_element(),
                        );
                    }
                    let empty = rows.is_empty();
                    menu.when_some(offline.clone(), |s, text| {
                        s.child(
                            div()
                                .id("catalog-offline")
                                .max_h(px(52.))
                                .overflow_y_scroll()
                                .px_2()
                                .pb_1()
                                .text_xs()
                                .text_color(p.text_muted)
                                .child(text),
                        )
                    })
                    .when(setting == Setting::Mode, |s| {
                        s.child(
                            div()
                                .px_2()
                                .pb_1()
                                .text_xs()
                                .text_color(p.secondary_label)
                                .child(t::modes_hint()),
                        )
                    })
                    .when_some(search.as_ref(), |s, search| {
                        s.child(
                            div().pb_1().child(
                                Input::new(search)
                                    .small()
                                    .cleanable(true)
                                    .prefix(Icon::new(Glyph::Search).xsmall()),
                            ),
                        )
                    })
                    .child(
                        v_flex()
                            .id((
                                "setting-choices",
                                profiles
                                    .iter()
                                    .position(|p| p.name == agent)
                                    .unwrap_or_default(),
                            ))
                            .max_h(
                                (window.viewport_size().height * 0.5
                                    - px(if new_thread { 155. } else { 122. })
                                    - px(if offline.is_some() { 56. } else { 0. }))
                                .min(px(360.)),
                            )
                            .overflow_y_scroll()
                            .gap_0p5()
                            .children(rows)
                            .when(empty, |s| {
                                s.child(
                                    div()
                                        .px_2()
                                        .py_2()
                                        .text_sm()
                                        .text_color(p.text_muted)
                                        .child(t::no_models()),
                                )
                            }),
                    )
                })
                .into_any_element(),
        )
    }

    fn transcript(&self, cx: &Context<Self>) -> AnyElement {
        let chat = &self.chats[self.active];
        let key = chat.key;
        let view = cx.weak_entity();
        let turns = MessageScroller::new(("turns", key), chat.scroll.clone(), move |ix, _, cx| {
            let Some(view) = view.upgrade() else {
                return div().into_any_element();
            };
            let Some(chat) = view.read(cx).chats.iter().find(|c| c.key == key) else {
                return div().into_any_element();
            };
            let p = palette(cx).clone();
            let Some(turn) = chat.turns.get(ix) else {
                return unread_turn(chat, ix, view.downgrade(), &p);
            };
            let plain = turn.plain.clone();
            let spend = view.read(cx).spend_visible(chat);
            let last = ix + 1 == chat.turns.len();
            let running = chat.busy() && last;
            let finished = !running;
            let mut subagents = chat.subagents.group(turn, ix);
            let pieces = subagents.pieces(turn);
            // Nothing else on screen shows that the agent is still at work.
            let pending = running
                && !matches!(pieces.last(), Some(Piece::Text(_) | Piece::Thought(_)))
                && turn.tools.iter().all(|t| t.call.status.finished())
                && !turn.permissions.iter().any(Asked::waiting);
            let newest = pieces.last().copied();
            let shown: Vec<AnyElement> = pieces
                .into_iter()
                .map(|piece| match piece {
                    Piece::Text(i) => crate::code::markdown(&turn.parts[i].text)
                        .stream_fade(true)
                        .into_any_element(),
                    Piece::Subagents(i) => subagents.render(i, chat, ix, view.downgrade(), cx),
                    Piece::Tool(i) => {
                        let id = (key * 1_000 + ix) * 1_000 + i;
                        let all = turn.shown_whole.contains(&id);
                        let acts = acts(view.downgrade(), key, ix);
                        tool_row(&turn.tools[i], (id, i), running, all, acts, cx)
                    }
                    Piece::Thought(i) => {
                        let live = running && newest == Some(piece);
                        let id = (key * 1_000 + ix) * 1_000 + i;
                        let acts = acts(view.downgrade(), key, ix);
                        thought_row(&turn.thoughts[i], (id, i), live, acts, cx)
                    }
                    Piece::Asked(i) => {
                        let id = (key * 1_000 + ix) * 1_000 + 500 + i;
                        let all = turn.shown_whole.contains(&id);
                        let spot = (key, ix, i);
                        let asked = &turn.permissions[i];
                        permission_card(
                            chat.subagents.requester(asked),
                            asked,
                            spot,
                            all,
                            view.downgrade(),
                            cx,
                        )
                    }
                })
                .collect();
            div()
                .w_full()
                .flex()
                .justify_center()
                .child(
                    v_flex()
                        .w_full()
                        .max_w(px(COLUMN))
                        .px_6()
                        .pt_4()
                        .pb_2()
                        .gap_3()
                        .when_some(
                            attachments::sent(&view.read(cx).engine, ix, &turn.attachments, &p),
                            |s, sent| s.child(h_flex().w_full().justify_end().child(sent)),
                        )
                        .when(!turn.question.trim().is_empty(), |s| {
                            s.child(
                                h_flex().w_full().justify_end().child(
                                    div()
                                        .max_w(relative(0.8))
                                        .rounded(px(16.))
                                        .bg(p.message_surface)
                                        .when(turn.marks.question, |s| s.bg(p.warning.opacity(0.3)))
                                        .px_4()
                                        .py_2p5()
                                        .text_color(p.text)
                                        // As typed: markdown would drop `<…>` as HTML.
                                        .child(SelectableText::new(
                                            ("question", ix),
                                            turn.question.clone(),
                                        )),
                                ),
                            )
                        })
                        .when(turn.fresh_session, |s| {
                            s.child(
                                h_flex()
                                    .gap_2()
                                    .text_xs()
                                    .text_color(p.secondary_label)
                                    .child(Icon::new(Glyph::Info).xsmall())
                                    .child(t::fresh_session()),
                            )
                        })
                        .children(shown)
                        .when(pending, |s| {
                            s.child(
                                h_flex()
                                    .gap_2()
                                    .text_sm()
                                    .text_color(p.text_muted)
                                    .child(div().size(px(6.)).rounded_full().bg(p.accent))
                                    .child(chat.status()),
                            )
                        })
                        .when_some(turn.notice.as_ref().map(TurnNotice::text), |s, text| {
                            s.child(div().text_xs().text_color(p.text_muted).child(text))
                        })
                        .when_some(
                            turn.checkpoint
                                .as_ref()
                                .filter(|checkpoint| finished && checkpoint.files > 0),
                            |s, checkpoint| {
                                let view = view.downgrade();
                                let files = checkpoint.files as u64;
                                s.child(
                                    h_flex().child(
                                        Button::new(("turn-changes", ix))
                                            .outline()
                                            .xsmall()
                                            .icon(Icon::new(Glyph::FileDiff))
                                            .label(match checkpoint.undone {
                                                true => t::turn_undone(files),
                                                false if checkpoint.late => t::turn_late(files),
                                                false => t::turn_changed(files),
                                            })
                                            .tooltip(t::turn_changes_hint())
                                            .on_click(move |_, window, cx| {
                                                let _ = view.update(cx, |this, cx| {
                                                    this.open_turn(key, ix, window, cx)
                                                });
                                            }),
                                    ),
                                )
                            },
                        )
                        .when(
                            finished && (!plain.is_empty() || usage::reported(turn, spend)),
                            |s| {
                                s.child(
                                    h_flex()
                                        .gap_1()
                                        .text_xs()
                                        .text_color(p.secondary_label)
                                        .child(agent_mark(chat.profile.name, 12., &p))
                                        .child(
                                            div()
                                                .mr_0p5()
                                                .child(agent_label(chat.profile.name).to_owned()),
                                        )
                                        .children(usage::reply(turn, ix, spend))
                                        .when(!plain.is_empty(), |s| {
                                            s.child(
                                                Button::new(("copy", ix))
                                                    .ghost()
                                                    .xsmall()
                                                    .icon(Icon::new(Glyph::Copy))
                                                    .tooltip(t::copy_answer())
                                                    .on_click(move |_, _, cx| {
                                                        cx.write_to_clipboard(
                                                            ClipboardItem::new_string(
                                                                plain.clone(),
                                                            ),
                                                        )
                                                    }),
                                            )
                                        }),
                                )
                            },
                        ),
                )
                .into_any_element()
        })
        .with_jump_button_label(t::jump_down())
        .size_full();
        // A new width makes the list forget the heights of all turns, also the
        // assumed ones: give those back, or the scrollbar covers only a few.
        // The turn at the top wraps anew: `remeasure` keeps the same part of
        // it above the window, see also `keep_place`.
        let (width, scroll) = (chat.width.clone(), chat.scroll.clone());
        let rewrapped = chat.rewrapped.clone();
        let resized = canvas(
            move |bounds, window, cx| {
                let before = width.replace(bounds.size.width);
                if before != bounds.size.width && before > px(0.) {
                    scroll.update(cx, |s, cx| s.remeasure(cx));
                    window.defer(cx, move |_, cx| {
                        scroll.update(cx, |s, cx| {
                            let state = std::mem::replace(s, MessageScrollerState::new(0, cx));
                            *s = state.with_uniform_item_height(px(TURN_HEIGHT));
                            rewrapped.set(true);
                            cx.notify();
                        });
                    });
                }
            },
            |_, _, _, _| {},
        );
        div()
            .relative()
            .size_full()
            .child(resized.absolute().size_full())
            .child(turns)
            .into_any_element()
    }

    /// A frame after a new width the scroller gives the assumed heights back
    /// and with them forgets the measured ones. Ask the list before that to
    /// keep the part of the turn above the window: while the width changes
    /// with every frame, the text would drift.
    fn keep_place(&self, cx: &mut Context<Self>) {
        let chat = &self.chats[self.active];
        if chat.rewrapped.take() {
            let scroll = chat.scroll.clone();
            // Drawn first, then this, then what the scroller defers.
            cx.defer(move |cx| scroll.update(cx, |s, cx| s.remeasure(cx)));
        }
    }

    /// Shown above the composer when the chat's provider is switched off.
    fn disabled_notice(&self, cx: &Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let profile = self.chats[self.active].profile;
        let index = self.profiles.iter().position(|p| p.name == profile.name);
        div().w_full().max_w(px(COLUMN)).px_6().pb_2().child(
            h_flex()
                .w_full()
                .gap_3()
                .rounded(px(12.))
                .border_1()
                .border_color(p.warning.opacity(0.35))
                .bg(p.warning_surface)
                .pl_3()
                .pr_2()
                .py_2()
                .child(
                    Icon::new(Glyph::CircleAlert)
                        .small()
                        .text_color(p.warning_foreground),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .text_color(p.text)
                        .child(t::provider_disabled(agent_label(profile.name))),
                )
                .child(
                    Button::new("disabled-settings")
                        .outline()
                        .small()
                        .icon(Icon::new(Glyph::Settings))
                        .label(t::open_settings())
                        .on_click(cx.listener(move |this, _, _, cx| this.open_settings(index, cx))),
                ),
        )
    }

    fn banner(&self, text: String, color: Hsla, surface: Hsla) -> impl IntoElement {
        div().w_full().max_w(px(COLUMN)).px_6().pb_2().child(
            div()
                .w_full()
                .rounded(px(12.))
                .border_1()
                .border_color(color.opacity(0.3))
                .bg(surface)
                .px_3()
                .py_2()
                .text_sm()
                .text_color(color)
                .child(text),
        )
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_files(cx);
        // However the drag ended, the window is drawn again without it.
        if self.files_edge.dragged && !cx.has_active_drag() {
            self.files_edge.dragged = false;
            self.keep_files_width(cx);
        }
        self.follow_defaults(cx);
        self.ready_forms(window, cx);
        self.tick_subagents(cx);
        self.find_step(cx);
        self.read_around(cx);
        self.keep_place(cx);
        self.read_subagents(cx);
        let available: f32 = window.viewport_size().width.into();
        let mut narrow = false;
        let width = files::fit(*self.side_width(), available);
        let panel = match self.files.clone() {
            Some(panel)
                if self.files_open
                    && !self.settings_open
                    && self.card().is_none()
                    && !self.listing() =>
            {
                let at_work = self.folders_at_work();
                panel.update(cx, |panel, _| {
                    panel.width = width;
                    panel.branches.at_work = at_work;
                });
                Some(panel.into_any_element())
            }
            _ => None,
        };
        let side = match self.device_panel(cx) {
            Some(device) => Some(device.into_any_element()),
            None if self.settings_open => None,
            None => self.side_view(panel, cx),
        };
        let side = side.map(|side| {
            narrow = available - SIDEBAR - width < NARROW;
            files::resizable(side, width, cx)
        });
        let inside = self.inside().cloned();
        let terminal = self.terminal_dock(window, cx);
        let p = palette(cx).clone();
        let drop_color = p.row_hover;
        let chat = &self.chats[self.active];
        let empty = !chat.started();
        let loading = match &chat.history {
            History::NotLoaded | History::Loading(_) => Some(t::loading_chat().to_owned()),
            History::Failed(error) => Some(error.clone()),
            History::Ready => None,
        };
        let error = chat
            .error
            .clone()
            .map(|error| {
                let next = if chat.queues() {
                    t::resuming_queue()
                } else {
                    t::next_message()
                };
                t::starts_session(&error, next)
            })
            .or_else(|| chat.setting_error.clone());
        let setup = self.offer_setup();
        let intro = match chat.folder_name() {
            _ if setup => t::setup_intro().to_owned(),
            Some(folder) => t::works_in_folder(&folder),
            None => t::pick_hint().to_owned(),
        };
        v_flex()
            .relative()
            .size_full()
            .bg(p.canvas)
            .text_color(p.text)
            .on_action(cx.listener(|this, _: &NewChat, w, cx| this.ask_new_chat(w, cx)))
            .on_action(cx.listener(|this, _: &OpenFolder, w, cx| this.open_folder(w, cx)))
            .on_action(cx.listener(|this, _: &OpenSettings, _, cx| this.open_settings(None, cx)))
            .on_action(cx.listener(|this, _: &ToggleFiles, _, cx| this.toggle_files(cx)))
            .on_action(cx.listener(|this, _: &ToggleTerminal, w, cx| this.toggle_terminal(w, cx)))
            .on_drag_move(
                cx.listener(|this, event: &DragMoveEvent<terminal::Edge>, w, cx| {
                    this.drag_terminal(event.event.position.y, w, cx);
                }),
            )
            .on_action(cx.listener(|this, _: &Jump, w, cx| this.toggle_jump(w, cx)))
            .on_action(cx.listener(|this, _: &FindInChat, w, cx| this.open_find(None, w, cx)))
            .on_action(cx.listener(|this, _: &RenameChat, w, cx| {
                this.rename_chat(this.chats[this.active].key, w, cx);
            }))
            .on_action(cx.listener(|this, _: &PinChat, _, cx| {
                this.pin_chat(this.chats[this.active].key, cx);
            }))
            .on_action(cx.listener(|this, _: &SaveFile, w, cx| this.save_file(w, cx)))
            .on_drag_move(
                cx.listener(|this, event: &DragMoveEvent<files::Edge>, window, cx| {
                    let (from, width) = this.files_edge.taken;
                    let wanted = width + from - f32::from(event.event.position.x);
                    *this.side_width() = files::fit(wanted, window.viewport_size().width.into());
                    cx.notify();
                }),
            )
            .child(
                TitleBar::new()
                    .on_close_window(|_, _, cx| unsaved::leave_window(cx, |w, _| w.remove_window()))
                    .child(
                        h_flex().gap_2().child(logo()).child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.text_muted)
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
                    .when(self.settings_open, |s| s.child(self.settings_view(cx)))
                    .when(!self.settings_open, |s| {
                        s.child(
                            v_flex()
                                .flex_1()
                                .h_full()
                                .min_w_0()
                                .child(
                                    h_flex()
                                        .flex_1()
                                        .min_h_0()
                                        .w_full()
                                        .child(
                                            v_flex()
                                                .flex_1()
                                                .h_full()
                                                .min_w_0()
                                                .items_center()
                                                .drag_over::<ExternalPaths>(move |s, _, _, _| {
                                                    s.bg(drop_color)
                                                })
                                                .on_drop(cx.listener(
                                                    |this, paths: &ExternalPaths, _, cx| {
                                                        if this.inside().is_none() {
                                                            this.attach_files(paths.paths(), cx);
                                                        }
                                                    },
                                                ))
                                                .child(self.header(narrow, cx))
                                                .when_some(self.warning.clone(), |s, warning| {
                                                    s.child(div().h(px(12.))).child(self.banner(
                                                        warning,
                                                        p.warning_foreground,
                                                        p.warning_surface,
                                                    ))
                                                })
                                                .children(self.cut_banner(cx))
                                                .map(|s| match &inside {
                                                    Some(id) => s.child(
                                                        div().flex_1().min_h_0().w_full().child(
                                                            self.subagent_conversation(
                                                                id, true, cx,
                                                            ),
                                                        ),
                                                    ),
                                                    None => s
                                                        .when(empty, |s| {
                                                            s.child(div().flex_1())
                                                                .child(
                                                                    div()
                                                                        .mb_1()
                                                                        .text_size(px(26.))
                                                                        .font_weight(
                                                                            FontWeight::SEMIBOLD,
                                                                        )
                                                                        .child(t::welcome()),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .mb_6()
                                                                        .px_6()
                                                                        .text_center()
                                                                        .text_sm()
                                                                        .text_color(p.text_muted)
                                                                        .child(intro),
                                                                )
                                                                .when(setup, |s| {
                                                                    s.child(
                                                                        self.setup_choices(&p, cx),
                                                                    )
                                                                })
                                                        })
                                                        .children(self.find_bar(cx))
                                                        .when(!empty, |s| match loading.clone() {
                                                            Some(text) => s.child(
                                                                v_flex()
                                                                    .flex_1()
                                                                    .justify_center()
                                                                    .text_sm()
                                                                    .text_color(p.text_muted)
                                                                    .child(text),
                                                            ),
                                                            None => s.child(
                                                                div()
                                                                    .flex_1()
                                                                    .min_h_0()
                                                                    .w_full()
                                                                    .child(self.transcript(cx)),
                                                            ),
                                                        })
                                                        .when_some(error, |s, error| {
                                                            s.child(self.banner(
                                                                error,
                                                                p.error_foreground,
                                                                p.error.opacity(0.1),
                                                            ))
                                                        })
                                                        .when(
                                                            !self.provider_enabled(
                                                                chat.profile.name,
                                                            ),
                                                            |s| s.child(self.disabled_notice(cx)),
                                                        )
                                                        .children(self.queue_card(cx))
                                                        .child(self.composer(cx))
                                                        .when(empty, |s| {
                                                            s.child(div().flex_1())
                                                                .child(div().flex_1())
                                                        }),
                                                })
                                                .child(div().h(px(16.)).flex_shrink_0()),
                                        )
                                        .children(side),
                                )
                                .children(terminal),
                        )
                    }),
            )
            .children(self.jump_view(cx))
    }
}

/// Takes the place of a saved turn until it is read.
fn unread_turn(chat: &Chat, turn: usize, view: WeakEntity<Workspace>, p: &Palette) -> AnyElement {
    let key = chat.key;
    let failure = chat.turns.failure(turn).map(str::to_owned);
    div()
        .w_full()
        .h(px(TURN_HEIGHT))
        .flex()
        .justify_center()
        .child(
            h_flex()
                .w_full()
                .max_w(px(COLUMN))
                .px_6()
                .gap_3()
                .justify_center()
                .text_sm()
                .text_color(p.text_muted)
                .child(match &failure {
                    Some(error) => error.clone(),
                    None => t::loading_chat().to_owned(),
                })
                .when(failure.is_some(), |s| {
                    s.child(
                        Button::new(("read-again", turn))
                            .outline()
                            .small()
                            .label(t::read_again())
                            .on_click(move |_, _, cx| {
                                let _ = view.update(cx, |this, cx| this.read_again(key, turn, cx));
                            }),
                    )
                }),
        )
        .into_any_element()
}

/// The model a choice stands for. Claude lists its account default as "Default
/// (recommended)" and names the model in the description: as another row does,
/// or by its id. Any other text is no name, and then the row keeps its own.
pub(super) fn model_name<'a>(list: &'a Choices, choice: &'a Choice) -> &'a str {
    if choice.id == "default"
        && let Some(described) = choice.description.as_deref().map(str::trim)
    {
        let named = list
            .choices
            .iter()
            .filter(|c| c.id != choice.id)
            .find(|c| c.name == described || c.id == described);
        if let Some(named) = named {
            return short_name(list, &named.name);
        }
        if described.contains('-') && !described.contains(char::is_whitespace) {
            return described;
        }
    }
    short_name(list, &choice.name)
}

/// A choice name without the provider prefix every choice shares, such as
/// Kilo's "Kilo Gateway/" in front of each model.
pub(super) fn short_name<'a>(list: &Choices, name: &'a str) -> &'a str {
    let mut name = name;
    if let Some((prefix, rest)) = name.split_once('/')
        && list.choices.len() > 1
        && list
            .choices
            .iter()
            .all(|c| c.name.split_once('/').is_some_and(|(p, _)| p == prefix))
    {
        name = rest;
    }
    // Some gateways repeat the vendor, e.g. "DeepSeek: DeepSeek V3".
    if let Some((vendor, model)) = name.split_once(": ")
        && model.starts_with(vendor)
    {
        return model;
    }
    name
}
