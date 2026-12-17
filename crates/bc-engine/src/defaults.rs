//! What a new chat starts with (SET-01): the last choice, then the project's
//! own file, then the settings of the user, the later ones stronger.
use crate::{Picks, Setting};
use std::{collections::BTreeMap, path::PathBuf};

/// By the id of the agent's profile.
pub type AgentPicks = BTreeMap<String, Picks>;

/// The user's settings for new chats, from `settings.json`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UserPicks {
    pub everywhere: AgentPicks,
    pub projects: BTreeMap<PathBuf, AgentPicks>,
}

/// Where a value comes from, the weakest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Layer {
    /// The agent's default, or what the user chose last.
    Last,
    /// `.better-code.json` in the folder of the project.
    Project,
    User,
    UserForProject,
}

/// The stronger layers, as they are for one agent in one project.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Overlays {
    pub project: Picks,
    pub user: Picks,
    pub user_for_project: Picks,
}

impl Overlays {
    pub fn over(&self, last: &Picks) -> Picks {
        self.resolve(last).0
    }

    /// The value and the layer of each setting.
    pub fn resolve(&self, last: &Picks) -> (Picks, [Layer; 3]) {
        let mut picks = last.clone();
        let mut from = [Layer::Last; 3];
        let layers = [
            (Layer::Project, &self.project),
            (Layer::User, &self.user),
            (Layer::UserForProject, &self.user_for_project),
        ];
        for (layer, own) in layers {
            if own.model.is_some() && own.model != picks.model {
                // Effort levels belong to a model.
                picks.effort = None;
                from[place(Setting::Effort)] = Layer::Last;
            }
            for setting in Setting::ALL {
                if let Some(value) = own.get(setting) {
                    picks.set(setting, Some(value.to_owned()));
                    from[place(setting)] = layer;
                }
            }
        }
        (picks, from)
    }
}

fn place(setting: Setting) -> usize {
    let at = Setting::ALL.iter().position(|one| *one == setting);
    at.expect("every setting is in ALL")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picks(model: &str, effort: &str, mode: &str) -> Picks {
        let some = |text: &str| (!text.is_empty()).then(|| text.to_owned());
        Picks {
            model: some(model),
            effort: some(effort),
            mode: some(mode),
        }
    }

    fn source(from: [Layer; 3], setting: Setting) -> Layer {
        from[place(setting)]
    }

    #[test]
    fn the_stronger_layer_wins_field_by_field() {
        let last = picks("haiku", "low", "default");
        let mut layers = Overlays::default();
        assert_eq!(layers.resolve(&last), (last.clone(), [Layer::Last; 3]));
        layers.project = picks("opus", "high", "plan");
        assert_eq!(layers.over(&last), picks("opus", "high", "plan"));
        layers.user = picks("", "medium", "");
        layers.user_for_project = picks("", "", "acceptEdits");
        let (found, from) = layers.resolve(&last);
        assert_eq!(found, picks("opus", "medium", "acceptEdits"));
        assert_eq!(source(from, Setting::Model), Layer::Project);
        assert_eq!(source(from, Setting::Effort), Layer::User);
        assert_eq!(source(from, Setting::Mode), Layer::UserForProject);
    }

    #[test]
    fn an_effort_does_not_follow_another_model() {
        let last = picks("haiku", "low", "");
        let mut layers = Overlays {
            project: picks("opus", "", ""),
            ..Overlays::default()
        };
        assert_eq!(layers.over(&last), picks("opus", "", ""));
        layers.project = picks("haiku", "", "");
        assert_eq!(layers.over(&last), last);
        layers.project = picks("opus", "max", "");
        layers.user = picks("haiku", "", "");
        let (found, from) = layers.resolve(&last);
        assert_eq!(found, picks("haiku", "", ""));
        assert_eq!(source(from, Setting::Effort), Layer::Last);
    }
}
