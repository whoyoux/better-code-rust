//! Settings → General: the language of the interface (SET-13), notifications
//! (THR-23) and the folder with the application logs (DIA-01).
//! Views read their texts while drawing, so most of the window changes by
//! itself. What keeps a copy of a text is listed in [`Workspace::set_language`].
use super::*;
use crate::theme::Palette;
use bc_i18n::{Lang, ui as t};
use gpui_kit::component::{
    Icon, IndexPath, Sizable as _,
    button::Button,
    select::{Select, SelectEvent, SelectState},
    switch::Switch,
    v_flex,
};
use gpui_kit::{assets::IconName as Glyph, prelude::FluentBuilder as _};
use std::sync::Arc;

/// Stores the language in the configuration folder.
pub type SaveLanguage = Arc<dyn Fn(Lang) -> Result<(), String> + Send + Sync>;

type Names = Vec<&'static str>;

pub(crate) struct LanguageUi {
    select: Entity<SelectState<Names>>,
    save: Option<SaveLanguage>,
    /// The last error of saving the choice.
    notice: Option<String>,
    _choice: Subscription,
}

impl LanguageUi {
    pub(crate) fn new(
        save: Option<SaveLanguage>,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Self {
        let names: Names = Lang::ALL.map(Lang::name).into();
        let current = Lang::ALL.iter().position(|lang| *lang == bc_i18n::lang());
        let select = cx.new(|cx| {
            SelectState::new(
                names,
                current.map(|row| IndexPath::default().row(row)),
                window,
                cx,
            )
        });
        let choice = cx.subscribe_in(
            &select,
            window,
            |this, _, event: &SelectEvent<Names>, window, cx| {
                let SelectEvent::Confirm(Some(name)) = event else {
                    return;
                };
                if let Some(lang) = Lang::ALL.into_iter().find(|lang| lang.name() == *name) {
                    this.set_language(lang, window, cx);
                }
            },
        );
        Self {
            select,
            save,
            notice: None,
            _choice: choice,
        }
    }
}

impl Workspace {
    /// Changes the language at once and saves it.
    pub(crate) fn set_language(&mut self, lang: Lang, window: &mut Window, cx: &mut Context<Self>) {
        if lang == bc_i18n::lang() {
            return;
        }
        self.show_language(lang, window, cx);
        self.settings.language.notice = self
            .settings
            .language
            .save
            .as_ref()
            .and_then(|save| save(lang).err())
            .map(t::language_not_saved);
    }

    /// Also the language someone wrote into the settings file.
    pub(crate) fn show_language(
        &mut self,
        lang: Lang,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        bc_i18n::set_lang(lang);
        let row = Lang::ALL.iter().position(|one| *one == lang);
        self.settings.language.select.update(cx, |select, cx| {
            let row = row.map(|row| IndexPath::default().row(row));
            select.set_selected_index(row, window, cx);
        });
        self.input.update(cx, |s, cx| {
            s.set_placeholder(t::write_message(), window, cx)
        });
        self.model_search
            .update(cx, |s, cx| s.set_placeholder(t::search_model(), window, cx));
        self.settings.refresh_placeholder(window, cx);
        if cfg!(target_os = "macos") {
            menus::show(cx);
        }
        cx.refresh_windows();
    }

    /// Creates the folder first: the user may have deleted it.
    pub(crate) fn open_logs(&mut self, cx: &mut Context<Self>) {
        let Some(dir) = &self.settings.log_dir else {
            return;
        };
        let created = std::fs::create_dir_all(dir);
        if created.is_ok() {
            cx.open_with_system(dir);
        }
        self.settings.log_notice = created.err().map(t::log_folder_unavailable);
        cx.notify();
    }

    pub(crate) fn general_page(&self, p: &Palette, cx: &Context<Self>) -> AnyElement {
        let ui = &self.settings.language;
        let notify = self.notices.settings;
        let card = |title: &'static str, hint: &'static str, control: AnyElement| {
            div()
                .flex()
                .items_center()
                .justify_between()
                .w_full()
                .gap_4()
                .p_4()
                .rounded(px(12.))
                .border_1()
                .border_color(p.border)
                .bg(p.card)
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_1()
                        .child(div().text_sm().font_weight(FontWeight::MEDIUM).child(title))
                        .child(div().text_xs().text_color(p.text_muted).child(hint)),
                )
                .child(control)
        };
        let notice = |text: &Option<String>| {
            text.clone()
                .map(|text| div().text_sm().text_color(p.error).child(text))
        };
        v_flex()
            .w_full()
            .gap_4()
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(20.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(t::general()),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(p.text_muted)
                            .child(t::general_intro()),
                    ),
            )
            .child(card(
                t::language(),
                t::language_hint(),
                div()
                    .w(px(180.))
                    .flex_shrink_0()
                    .child(Select::new(&ui.select).accessibility_label(t::language()))
                    .into_any_element(),
            ))
            .children(notice(&ui.notice))
            .child(card(
                t::notifications(),
                t::notifications_hint(),
                Switch::new("notifications")
                    .small()
                    .checked(notify.enabled)
                    .on_click(cx.listener(move |this, on, _, cx| {
                        let wanted = Notifications {
                            enabled: *on,
                            ..notify
                        };
                        this.set_notifications(wanted, cx);
                    }))
                    .into_any_element(),
            ))
            .when(notify.enabled, |s| {
                s.child(card(
                    t::notification_titles(),
                    t::notification_titles_hint(),
                    Switch::new("notification-titles")
                        .small()
                        .checked(notify.chat_titles)
                        .on_click(cx.listener(move |this, on, _, cx| {
                            let wanted = Notifications {
                                chat_titles: *on,
                                ..notify
                            };
                            this.set_notifications(wanted, cx);
                        }))
                        .into_any_element(),
                ))
            })
            .children(notice(&self.notices.problem))
            .when_some(self.settings.desktop.shortcut.as_ref(), |s, shortcut| {
                s.child(card(
                    t::desktop_shortcut(),
                    t::desktop_shortcut_hint(),
                    Switch::new("desktop-shortcut")
                        .small()
                        .checked(shortcut.exists())
                        .on_click(cx.listener(|this, on, _, cx| this.set_desktop_shortcut(*on, cx)))
                        .into_any_element(),
                ))
            })
            .children(notice(&self.settings.desktop.notice))
            .when(self.settings.log_dir.is_some(), |s| {
                s.child(card(
                    t::logs(),
                    t::logs_hint(),
                    Button::new("open-logs")
                        .small()
                        .outline()
                        .icon(Icon::new(Glyph::FolderOpen))
                        .label(t::open_log_folder())
                        .on_click(cx.listener(|this, _, _, cx| this.open_logs(cx)))
                        .into_any_element(),
                ))
            })
            .children(notice(&self.settings.log_notice))
            .into_any_element()
    }
}
