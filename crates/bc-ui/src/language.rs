//! Settings → General: the language of the interface (SET-13).
//! Views read their texts while drawing, so most of the window changes by
//! itself. What keeps a copy of a text is listed in [`Workspace::set_language`].
use super::*;
use crate::theme::Palette;
use bc_i18n::{Lang, ui as t};
use gpui_kit::component::{
    IndexPath,
    select::{Select, SelectEvent, SelectState},
    v_flex,
};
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
        bc_i18n::set_lang(lang);
        self.settings.language.notice = self
            .settings
            .language
            .save
            .as_ref()
            .and_then(|save| save(lang).err())
            .map(t::language_not_saved);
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

    pub(crate) fn general_page(&self, p: &Palette, _: &Context<Self>) -> AnyElement {
        let ui = &self.settings.language;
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
            .child(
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
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(t::language()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(p.text_muted)
                                    .child(t::language_hint()),
                            ),
                    )
                    .child(
                        div()
                            .w(px(180.))
                            .flex_shrink_0()
                            .child(Select::new(&ui.select).accessibility_label(t::language())),
                    ),
            )
            .children(
                ui.notice
                    .clone()
                    .map(|notice| div().text_sm().text_color(p.error).child(notice)),
            )
            .into_any_element()
    }
}
