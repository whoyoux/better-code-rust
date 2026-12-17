//! What a new chat starts with in a project (SET-01): the layers of
//! `bc_engine::defaults` put over the last choice, and Settings → Project,
//! which says where each value comes from.
use super::*;
use crate::identity::{agent_label, agent_mark};
use crate::theme::{Palette, palette};
use bc_engine::defaults::{AgentPicks, Layer, Overlays, UserPicks};
use bc_i18n::ui as t;
use gpui_kit::component::{
    Disableable as _, Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::{assets::IconName as Glyph, prelude::FluentBuilder as _};
use std::sync::Arc;

/// `.better-code.json` of one project, with only the fields it may set.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProjectFile {
    pub exists: bool,
    pub agents: AgentPicks,
    /// Messages naming the field.
    pub problems: Vec<String>,
}

/// One field of the user's settings; without a value it is removed.
pub struct SavedPick {
    /// `None` for the settings of every project.
    pub project: Option<PathBuf>,
    pub agent: &'static str,
    pub setting: Setting,
    pub value: Option<String>,
}

/// The files behind the layers. Both calls block.
pub trait AgentSettings: Send + Sync {
    fn project(&self, folder: &std::path::Path) -> ProjectFile;
    fn save(&self, picks: &[SavedPick]) -> Result<(), String>;
}

#[derive(Default)]
pub(crate) struct Defaults {
    pub user: UserPicks,
    files: Option<Arc<dyn AgentSettings>>,
    projects: HashMap<PathBuf, ProjectFile>,
    reading: HashSet<PathBuf>,
    pub(crate) saving: bool,
    problem: Option<String>,
}

/// How an unsent chat got its picks. Once they differ, the user changed them.
#[derive(Clone)]
pub(crate) struct Begun {
    agent: &'static str,
    last: Picks,
    over: Overlays,
    picks: Picks,
}

impl Defaults {
    pub(crate) fn new(user: UserPicks, files: Option<Arc<dyn AgentSettings>>) -> Self {
        Self {
            user,
            files,
            ..Self::default()
        }
    }

    fn overlays(&self, agent: &str, folder: Option<&PathBuf>) -> Overlays {
        let of = |picks: Option<&AgentPicks>| {
            let picks = picks.and_then(|picks| picks.get(agent));
            picks.cloned().unwrap_or_default()
        };
        let file = folder.and_then(|folder| self.projects.get(folder));
        Overlays {
            project: of(file.map(|file| &file.agents)),
            user: of(Some(&self.user.everywhere)),
            user_for_project: of(folder.and_then(|folder| self.user.projects.get(folder))),
        }
    }
}

/// The picks of an unsent chat after its layers changed. `None` leaves them.
fn begin(
    begun: &mut Option<Begun>,
    agent: &'static str,
    picks: &Picks,
    over: Overlays,
) -> Option<Picks> {
    let last = match begun.as_mut().filter(|begun| begun.agent == agent) {
        None => picks.clone(),
        Some(known) if known.over == over => return None,
        Some(known) if known.picks == *picks => known.last.clone(),
        Some(known) => {
            known.over = over;
            return None;
        }
    };
    let picks = over.over(&last);
    *begun = Some(Begun {
        agent,
        last,
        over,
        picks: picks.clone(),
    });
    Some(picks)
}

impl Workspace {
    /// Gives the open chat, before its first message, what its project and the
    /// user's settings say.
    pub(crate) fn follow_defaults(&mut self, cx: &mut Context<Self>) {
        let folder = self.chats[self.active].project.clone();
        if let Some(folder) = folder
            && !self.defaults.projects.contains_key(&folder)
        {
            self.read_project(folder, cx);
        }
        for chat in [Some(&mut self.chats[self.active]), self.preview.as_mut()]
            .into_iter()
            .flatten()
        {
            if chat.started() || chat.connected() {
                continue;
            }
            let over = self
                .defaults
                .overlays(chat.profile.id, chat.project.as_ref());
            if let Some(picks) = begin(&mut chat.begun, chat.profile.id, &chat.picks, over) {
                chat.picks = picks;
            }
        }
    }

    /// Reads the file of a project; what it said before holds meanwhile.
    pub(crate) fn read_project(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        let Some(files) = self.defaults.files.clone() else {
            return;
        };
        if !self.defaults.reading.insert(folder.clone()) {
            return;
        }
        cx.spawn(async move |this, cx| {
            let at = folder.clone();
            let read = cx.background_spawn(async move { files.project(&at) });
            let found = read.await;
            let _ = this.update(cx, |this, cx| {
                this.defaults.reading.remove(&folder);
                this.defaults.projects.insert(folder, found);
                cx.notify();
            });
        })
        .detach();
    }

    /// The file of the open project may have changed.
    pub(crate) fn reread_project(&mut self, cx: &mut Context<Self>) {
        if let Some(folder) = self.chats[self.active].project.clone() {
            self.read_project(folder, cx);
        }
    }

    fn save_picks(&mut self, picks: Vec<SavedPick>, cx: &mut Context<Self>) {
        let Some(files) = self.defaults.files.clone() else {
            return;
        };
        if self.defaults.saving || picks.is_empty() {
            return;
        }
        self.defaults.saving = true;
        cx.spawn(async move |this, cx| {
            let save = cx.background_spawn(async move { (files.save(&picks), picks) });
            let (saved, picks) = save.await;
            let _ = this.update(cx, |this, cx| {
                this.defaults.saving = false;
                this.defaults.problem = saved.as_ref().err().map(t::settings_not_saved);
                if saved.is_ok() {
                    for pick in picks {
                        let user = &mut this.defaults.user;
                        let agents = match pick.project {
                            Some(folder) => user.projects.entry(folder).or_default(),
                            None => &mut user.everywhere,
                        };
                        let own = agents.entry(pick.agent.to_owned()).or_default();
                        own.set(pick.setting, pick.value);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Keeps the open chat's agent settings for new chats in its project.
    pub(crate) fn keep_for_project(&mut self, cx: &mut Context<Self>) {
        let chat = &self.chats[self.active];
        let Some(project) = &chat.project else {
            return;
        };
        let picks = Setting::ALL.into_iter().filter_map(|setting| {
            Some(SavedPick {
                project: Some(project.clone()),
                agent: chat.profile.id,
                setting,
                value: Some(chat.current(setting)?.to_owned()),
            })
        });
        self.save_picks(picks.collect(), cx);
    }

    #[cfg(feature = "visual-test")]
    pub(crate) fn effort_source(&self) -> Layer {
        let chat = &self.chats[self.active];
        let over = self
            .defaults
            .overlays(chat.profile.id, chat.project.as_ref());
        let at = Setting::ALL.iter().position(|s| *s == Setting::Effort);
        over.resolve(&self.picks_for(chat.profile)).1[at.expect("effort")]
    }

    #[cfg(feature = "visual-test")]
    pub(crate) fn forget_all(&mut self, cx: &mut Context<Self>) {
        let chat = &self.chats[self.active];
        let picks = Setting::ALL.map(|setting| SavedPick {
            project: chat.project.clone(),
            agent: chat.profile.id,
            setting,
            value: None,
        });
        self.save_picks(picks.into(), cx);
    }

    pub(crate) fn project_page(&self, p: &Palette, cx: &Context<Self>) -> AnyElement {
        let chat = &self.chats[self.active];
        let folder = chat.project.as_ref();
        let file = folder.and_then(|folder| self.defaults.projects.get(folder));
        let problems = file
            .map(|file| file.problems.as_slice())
            .unwrap_or_default();
        let enabled = self.profiles.iter().copied();
        let enabled = enabled.filter(|profile| self.provider_enabled(profile.name));
        let muted = |text: String| div().text_sm().text_color(p.text_muted).child(text);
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
                            .child(t::project_page()),
                    )
                    .child(muted(t::project_intro().into()))
                    .child(match folder {
                        Some(folder) => muted(folder.display().to_string()),
                        None => muted(t::project_none().into()),
                    })
                    .when(file.is_some_and(|file| !file.exists), |s| {
                        s.child(muted(t::project_no_file().into()))
                    }),
            )
            .when(!problems.is_empty(), |s| {
                s.child(
                    v_flex()
                        .w_full()
                        .gap_1()
                        .p_4()
                        .rounded(px(12.))
                        .border_1()
                        .border_color(p.warning.opacity(0.35))
                        .bg(p.warning_surface)
                        .text_sm()
                        .text_color(p.warning_foreground)
                        .child(t::project_ignored())
                        .children(problems.iter().take(12).map(|problem| {
                            div()
                                .text_xs()
                                .child(problem.chars().take(300).collect::<String>())
                        })),
                )
            })
            .children(
                self.defaults
                    .problem
                    .clone()
                    .map(|text| div().text_sm().text_color(p.error).child(text)),
            )
            .children(enabled.map(|profile| self.agent_defaults(profile, p, cx)))
            .into_any_element()
    }

    /// The values one agent starts with, each with its source.
    fn agent_defaults(&self, profile: Profile, p: &Palette, cx: &Context<Self>) -> Div {
        let chat = &self.chats[self.active];
        let folder = chat.project.clone();
        let over = self.defaults.overlays(profile.id, folder.as_ref());
        let (picks, from) = over.resolve(&self.picks_for(profile));
        let keep = folder.is_some()
            && self.defaults.files.is_some()
            && chat.profile.id == profile.id
            && Setting::ALL.into_iter().any(|s| chat.current(s).is_some());
        let rows = Setting::ALL.into_iter().zip(from).map(|(setting, from)| {
            let value = picks.get(setting).map(|id| {
                let key = (profile.name.to_owned(), setting, id.to_owned());
                self.names
                    .get(&key)
                    .cloned()
                    .unwrap_or_else(|| id.to_owned())
            });
            let source = match from {
                Layer::Last if value.is_none() => t::source_agent(),
                Layer::Last => t::source_last(),
                Layer::Project => t::source_project(),
                Layer::User => t::source_user(),
                Layer::UserForProject => t::source_user_project(),
            };
            let project = folder.clone().filter(|_| from == Layer::UserForProject);
            let own = matches!(from, Layer::User | Layer::UserForProject);
            h_flex()
                .w_full()
                .min_h(px(28.))
                .gap_3()
                .text_sm()
                .child(
                    div()
                        .w(px(110.))
                        .flex_shrink_0()
                        .text_color(p.text_muted)
                        .child(match setting {
                            Setting::Model => t::project_model(),
                            Setting::Effort => t::project_effort(),
                            Setting::Mode => t::project_mode(),
                        }),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(value.unwrap_or_else(|| "—".into())),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_xs()
                        .text_color(p.text_muted)
                        .child(source),
                )
                .child(div().w(px(28.)).flex_shrink_0().when(own, |s| {
                    let at = format!("project-reset-{}-{setting:?}", profile.id);
                    s.child(
                        Button::new(SharedString::from(at))
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(Glyph::Undo2))
                            .tooltip(t::project_reset())
                            .disabled(self.defaults.saving)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let pick = SavedPick {
                                    project: project.clone(),
                                    agent: profile.id,
                                    setting,
                                    value: None,
                                };
                                this.save_picks(vec![pick], cx);
                            })),
                    )
                }))
        });
        v_flex()
            .w_full()
            .gap_1()
            .p_4()
            .rounded(px(12.))
            .border_1()
            .border_color(p.border)
            .bg(p.card)
            .child(
                h_flex()
                    .gap_2()
                    .pb_1()
                    .text_sm()
                    .font_weight(FontWeight::MEDIUM)
                    .child(agent_mark(profile.name, 16., palette(cx)))
                    .child(agent_label(profile.name)),
            )
            .children(rows)
            .when(keep, |s| {
                s.child(
                    h_flex().pt_2().child(
                        Button::new(("project-keep", chat.key))
                            .outline()
                            .small()
                            .label(t::project_keep())
                            .disabled(self.defaults.saving)
                            .on_click(cx.listener(|this, _, _, cx| this.keep_for_project(cx))),
                    ),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{Overlays, Picks, begin};

    #[test]
    fn the_users_change_in_a_chat_outlives_the_files() {
        let model = |id: &str| Picks {
            model: Some(id.into()),
            ..Picks::default()
        };
        let project = |id: &str| Overlays {
            project: model(id),
            ..Overlays::default()
        };
        let mut begun = None;
        let mut picks = model("last");
        // The file is read a moment after the chat opens, and can change.
        for (over, expected) in [
            (Overlays::default(), "last"),
            (project("opus"), "opus"),
            (project("haiku"), "haiku"),
            (Overlays::default(), "last"),
            (project("opus"), "opus"),
        ] {
            picks = begin(&mut begun, "claude", &picks, over.clone()).unwrap();
            assert_eq!(picks, model(expected));
            assert!(begin(&mut begun, "claude", &picks, over).is_none());
        }
        let chosen = model("sonnet");
        assert!(begin(&mut begun, "claude", &chosen, project("haiku")).is_none());
        assert!(begin(&mut begun, "claude", &chosen, project("opus")).is_none());
        // Another agent starts over from its own last choice.
        let other = begin(&mut begun, "codex", &model("astra"), Overlays::default());
        assert_eq!(other, Some(model("astra")));
    }
}
