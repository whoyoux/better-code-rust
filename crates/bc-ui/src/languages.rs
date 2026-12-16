//! Settings → Code: the language servers behind the hints in the editor
//! (PNL-16). Nothing is downloaded before the user saw what it is.
use super::*;
use crate::{
    hints::Languages,
    settings::{Note, Page, Step, confirm_card, fact, install_details, install_progress, note_box},
    theme::Palette,
};
use bc_engine::{InstallEvent, InstallStage, LanguageStatus};
use bc_i18n::ui as t;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    switch::Switch,
    v_flex,
};
use gpui_kit::{assets::IconName as Glyph, prelude::FluentBuilder as _};

/// What the page does with one server at a time.
#[derive(Default)]
pub(crate) struct CodeUi {
    pub(crate) step: Step,
    pub(crate) stage: Option<InstallStage>,
    note: Option<Note>,
}

impl Workspace {
    /// From the editor: the details of what is missing, ready to confirm.
    pub(crate) fn show_languages(&mut self, cx: &mut Context<Self>) {
        self.open_settings(None, cx);
        self.settings.page = Page::Code;
        let missing = cx.global::<Languages>().known.iter();
        let missing = missing.filter(|language| language.installed.is_none());
        if let Some(id) = missing.map(|language| language.id).next()
            && matches!(self.settings.code.step, Step::Idle)
        {
            self.ask_language(id, cx);
        }
    }

    fn ask_language(&mut self, id: &'static str, cx: &mut Context<Self>) {
        let ui = &mut self.settings.code;
        match self.engine.language_plan(id) {
            Ok(plan) => {
                ui.note = None;
                ui.step = Step::ConfirmInstall(plan.into());
            }
            Err(error) => ui.note = Some(Note::error(format!("{error:#}"))),
        }
        cx.notify();
    }

    pub(crate) fn install_language(&mut self, id: &'static str, cx: &mut Context<Self>) {
        let ui = &mut self.settings.code;
        let Step::ConfirmInstall(plan) = std::mem::take(&mut ui.step) else {
            return;
        };
        // A running program cannot be replaced on Windows.
        cx.update_global(|languages: &mut Languages, _| languages.installing = Some(id));
        let mut installation = self.engine.install(*plan);
        ui.stage = None;
        ui.note = None;
        let task = cx.spawn(async move |this, cx| {
            while let Some(event) = installation.events.recv().await {
                let finished = matches!(event, InstallEvent::Finished(_));
                let updated = this.update(cx, |this, cx| {
                    let ui = &mut this.settings.code;
                    match event {
                        InstallEvent::Stage(stage) => ui.stage = Some(stage),
                        InstallEvent::Output(_) => {}
                        InstallEvent::Finished(result) => {
                            ui.note = result.err().map(Note::error);
                            this.language_installed(cx);
                        }
                    }
                    cx.notify();
                });
                if finished || updated.is_err() {
                    return;
                }
            }
        });
        self.settings.code.step = Step::Installing(task);
        cx.notify();
    }

    fn language_installed(&mut self, cx: &mut Context<Self>) {
        self.settings.code.step = Step::Idle;
        cx.update_global(|languages: &mut Languages, _| languages.installing = None);
        Languages::load(&self.engine, cx);
    }

    fn cancel_language(&mut self, cx: &mut Context<Self>) {
        // Dropping the installation stops it and removes what it left.
        self.settings.code.note = Some(Note::info(t::install_cancelled()));
        self.language_installed(cx);
        cx.notify();
    }

    pub(crate) fn code_page(&self, p: &Palette, cx: &Context<Self>) -> AnyElement {
        let languages = cx.global::<Languages>();
        let mono = cx.theme().mono_font_family.clone();
        let note = self.settings.code.note.as_ref();
        let error = languages.error.clone();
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
                            .child(t::code()),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(p.text_muted)
                            .child(t::code_intro()),
                    ),
            )
            .children(error.map(|text| div().text_sm().text_color(p.error).child(text)))
            .when(languages.known.is_empty(), |s| {
                s.child(
                    div()
                        .text_sm()
                        .text_color(p.text_muted)
                        .child(t::code_unavailable()),
                )
            })
            .children(
                languages
                    .known
                    .iter()
                    .map(|language| self.language_card(language, p, &mono, cx)),
            )
            .children(note.map(|note| note_box(note, p, mono.clone(), cx)))
            .into_any_element()
    }

    fn language_card(
        &self,
        language: &LanguageStatus,
        p: &Palette,
        mono: &SharedString,
        cx: &Context<Self>,
    ) -> AnyElement {
        let id = language.id;
        let languages = cx.global::<Languages>();
        let on = !languages.off.contains(id);
        let missing = language.installed.is_none();
        let files = language.extensions.iter().map(|e| format!(".{e}"));
        let action =
            match &self.settings.code.step {
                Step::ConfirmInstall(plan) => confirm_card(p)
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .child(t::install_question(language.name)),
                    )
                    .child(install_details(
                        plan,
                        vec![(language.license, language.license_page)],
                        p,
                        mono,
                        true,
                    ))
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                Button::new("language-confirm")
                                    .primary()
                                    .small()
                                    .icon(Icon::new(Glyph::Download))
                                    .label(t::install_confirm())
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.install_language(id, cx)
                                    })),
                            )
                            .child(
                                Button::new("language-cancel")
                                    .ghost()
                                    .small()
                                    .label(t::cancel())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.settings.code.step = Step::Idle;
                                        cx.notify();
                                    })),
                            ),
                    )
                    .into_any_element(),
                Step::Installing(_) => h_flex()
                    .gap_3()
                    .child(install_progress(self.settings.code.stage, p))
                    .child(
                        Button::new("language-stop")
                            .outline()
                            .small()
                            .label(t::cancel())
                            .on_click(cx.listener(|this, _, _, cx| this.cancel_language(cx))),
                    )
                    .into_any_element(),
                _ => h_flex()
                    .child(
                        Button::new("language-install")
                            .when(missing, |b| b.primary())
                            .when(!missing, |b| b.outline())
                            .small()
                            .icon(Icon::new(Glyph::Download))
                            .label(if missing {
                                t::install()
                            } else {
                                t::reinstall()
                            })
                            .tooltip(t::shows_plan())
                            .disabled(!matches!(self.settings.code.step, Step::Idle))
                            .on_click(cx.listener(move |this, _, _, cx| this.ask_language(id, cx))),
                    )
                    .into_any_element(),
            };
        v_flex()
            .w_full()
            .gap_4()
            .p_4()
            .rounded(px(12.))
            .border_1()
            .border_color(p.border)
            .bg(p.card)
            .child(
                h_flex()
                    .w_full()
                    .gap_4()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(language.name),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(p.text_muted)
                                    .child(files.collect::<Vec<_>>().join("  ")),
                            ),
                    )
                    .child(
                        Switch::new(id)
                            .small()
                            .checked(on)
                            .tooltip(t::hints_switch())
                            .on_click(cx.listener(move |this, on, _, cx| {
                                Languages::switch(id, *on, &this.engine, cx)
                            })),
                    ),
            )
            .child(
                v_flex()
                    .w_full()
                    .gap_2p5()
                    .child(fact(
                        t::plan_version(),
                        language
                            .installed
                            .clone()
                            .unwrap_or_else(|| t::language_not_installed().into()),
                        None,
                        p,
                    ))
                    .when(!missing, |s| {
                        let folder = language.folder.display().to_string();
                        s.child(fact(t::target_folder(), folder, Some(mono), p))
                    }),
            )
            .child(action)
            .into_any_element()
    }
}
