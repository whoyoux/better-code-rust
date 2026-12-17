//! What new chats start with (SET-01): `agents` and `projects` in the user's
//! `settings.json`, and `.better-code.json` in the folder of a project.
//!
//! The project's file comes with a repository, so it can come from anyone. It
//! takes only the fields below. It cannot choose the agent or its program, and
//! the only mode it can choose is one in which the agent changes nothing.
use crate::settings::{self, MAX_FILE_BYTES, read_up_to};
use anyhow::{Context, Result, ensure};
use bc_agent::PROFILES;
use bc_engine::{
    Picks, Setting,
    defaults::{AgentPicks, UserPicks},
};
use bc_i18n::app as t;
use bc_theme::Json;
use bc_ui::{AgentSettings, ProjectFile, SavedPick};
use serde_json::json;
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

pub(crate) const FILE: &str = ".better-code.json";
const VERSION: u64 = 1;
const FIELDS: [(&str, Setting); 3] = [
    ("model", Setting::Model),
    ("effort", Setting::Effort),
    ("mode", Setting::Mode),
];
/// No agent names its choices with more.
const MOST_CHARS: usize = 200;

fn name(setting: Setting) -> &'static str {
    let known = FIELDS.iter().find(|(_, one)| *one == setting);
    known.map_or("", |(name, _)| name)
}

/// The mode of this agent in which it only reads. A project may define the
/// modes of Kilo Code itself, so none of them is safe to name.
fn careful_mode(agent: &str) -> Option<&'static str> {
    match agent {
        "claude" => Some("plan"),
        "codex" => Some("read-only"),
        _ => None,
    }
}

/// Reads `agents`. What is wrong is named with `path` and left out.
fn agents(value: &Json, path: &str, own: bool, problems: &mut Vec<String>) -> AgentPicks {
    let mut found = AgentPicks::new();
    let Some(agents) = value.as_object() else {
        if !value.is_null() {
            problems.push(format!("{path}: {}", t::object_expected()));
        }
        return found;
    };
    for (agent, fields) in agents {
        let path = format!("{path}.{agent}");
        if !PROFILES.iter().any(|profile| profile.id == agent) {
            let known: Vec<_> = PROFILES.iter().map(|profile| profile.id).collect();
            problems.push(format!("{path}: {}", t::unknown_agent(known.join(", "))));
            continue;
        }
        let Some(fields) = fields.as_object() else {
            problems.push(format!("{path}: {}", t::object_expected()));
            continue;
        };
        let mut picks = Picks::default();
        for (field, value) in fields {
            let path = format!("{path}.{field}");
            let Some((_, setting)) = FIELDS.iter().find(|(name, _)| name == field) else {
                problems.push(format!("{path}: {}", t::field_not_allowed()));
                continue;
            };
            let text = value.as_str().map(str::trim);
            let Some(text) = text.filter(|s| !s.is_empty() && s.chars().count() <= MOST_CHARS)
            else {
                if !value.is_null() {
                    problems.push(format!("{path}: {}", t::text_expected()));
                }
                continue;
            };
            if *setting == Setting::Mode && !own && careful_mode(agent) != Some(text) {
                let only = careful_mode(agent);
                let reason = only.map_or_else(|| t::no_project_mode().into(), t::only_project_mode);
                problems.push(format!("{path}: {reason}"));
                continue;
            }
            picks.set(*setting, Some(text.to_owned()));
        }
        if picks != Picks::default() {
            found.insert(agent.clone(), picks);
        }
    }
    found
}

/// The user's own part of `settings.json`.
pub(crate) fn user_picks(root: &Json, file: &str, problems: &mut Vec<String>) -> UserPicks {
    let everywhere = agents(&root["agents"], &format!("{file}: agents"), true, problems);
    let mut projects = std::collections::BTreeMap::new();
    match &root["projects"] {
        Json::Null => {}
        Json::Object(known) => {
            for (folder, value) in known {
                let path = format!("{file}: projects.{folder}");
                if !value.is_object() {
                    problems.push(format!("{path}: {}", t::object_expected()));
                    continue;
                }
                let picks = agents(&value["agents"], &format!("{path}.agents"), true, problems);
                projects.insert(PathBuf::from(folder), picks);
            }
        }
        _ => problems.push(format!("{file}: projects: {}", t::object_expected())),
    }
    UserPicks {
        everywhere,
        projects,
    }
}

/// Reads the file of a project, which may be wrong in any way.
fn read(folder: &Path) -> Result<Option<Json>> {
    let path = folder.join(FILE);
    match fs::symlink_metadata(&path) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        // A link could name any file of the user.
        other => ensure!(other?.is_file(), t::settings_not_file()),
    }
    let text = read_up_to(&path, MAX_FILE_BYTES)?.with_context(t::file_over_limit)?;
    let root = bc_theme::parse_json(FILE, &text)?;
    ensure!(root.is_object(), t::settings_not_object());
    Ok(Some(root))
}

pub(crate) fn project_file(folder: &Path) -> ProjectFile {
    let root = match read(folder) {
        Ok(None) => return ProjectFile::default(),
        Ok(Some(root)) => root,
        Err(error) => {
            return ProjectFile {
                exists: true,
                problems: vec![format!("{FILE}: {error:#}")],
                ..ProjectFile::default()
            };
        }
    };
    let mut problems = Vec::new();
    for (field, value) in root.as_object().into_iter().flatten() {
        match field.as_str() {
            "$schema" | "agents" => {}
            "version" if value.as_u64() == Some(VERSION) => {}
            "version" => {
                problems.push(format!("{FILE}: version: {}", t::version_expected(VERSION)))
            }
            _ => problems.push(format!("{FILE}: {field}: {}", t::field_not_allowed())),
        }
    }
    ProjectFile {
        exists: true,
        agents: agents(
            &root["agents"],
            &format!("{FILE}: agents"),
            false,
            &mut problems,
        ),
        problems,
    }
}

/// `root[path…]`, made where it is missing. Anything that is not an object is
/// the user's text and stays.
fn object<'a>(mut root: &'a mut Json, path: &[&str]) -> Result<&'a mut Json> {
    for key in path {
        if root.get(*key).is_none_or(Json::is_null) {
            root[*key] = json!({});
        }
        root = &mut root[*key];
        ensure!(
            root.is_object(),
            "{}: {}",
            path.join("."),
            t::object_expected()
        );
    }
    Ok(root)
}

/// Removes `root[path…]` and the objects left empty above it.
fn remove(root: &mut Json, path: &[&str]) {
    let Some((first, rest)) = path.split_first() else {
        return;
    };
    let Some(fields) = root.as_object_mut() else {
        return;
    };
    let empty = match fields.get_mut(*first) {
        Some(below) if !rest.is_empty() => {
            remove(below, rest);
            below.as_object().is_some_and(serde_json::Map::is_empty)
        }
        _ => rest.is_empty(),
    };
    if empty {
        fields.remove(*first);
    }
}

/// The names the file has for this folder. On Windows the user may write it
/// with `/`. Of several, the last one is in effect.
fn spellings(root: &Json, folder: &Path) -> Vec<String> {
    let known = root["projects"].as_object().into_iter().flatten();
    known
        .filter(|(name, _)| Path::new(name) == folder)
        .map(|(name, _)| name.clone())
        .collect()
}

pub(crate) fn save(config: &Path, picks: &[SavedPick]) -> Result<()> {
    settings::update(config, |root| {
        for pick in picks {
            let field = name(pick.setting);
            let Some(folder) = &pick.project else {
                let path = ["agents", pick.agent];
                match &pick.value {
                    Some(value) => object(root, &path)?[field] = value.as_str().into(),
                    None => remove(root, &[path[0], path[1], field]),
                }
                continue;
            };
            let mut names = spellings(root, folder);
            if let Some(value) = &pick.value {
                let name = match names.pop() {
                    Some(name) => name,
                    None => folder.to_str().with_context(t::file_not_text)?.to_owned(),
                };
                let path = ["projects", &name, "agents", pick.agent];
                object(root, &path)?[field] = value.as_str().into();
            } else {
                for name in &names {
                    remove(root, &["projects", name, "agents", pick.agent, field]);
                }
            }
        }
        Ok(())
    })
}

/// The `agents` object of the schema of `settings.json`.
pub(crate) fn schema() -> Json {
    let text = json!({ "type": "string", "maxLength": MOST_CHARS });
    let fields: serde_json::Map<_, _> = FIELDS
        .iter()
        .map(|(name, _)| ((*name).to_owned(), text.clone()))
        .collect();
    let picks = json!({ "type": "object", "additionalProperties": false, "properties": fields });
    let agents: serde_json::Map<_, _> = PROFILES
        .iter()
        .map(|profile| (profile.id.to_owned(), picks.clone()))
        .collect();
    json!({ "type": "object", "additionalProperties": false, "properties": agents })
}

/// What Settings → Project asks of the files.
pub struct ConfigAgents(pub PathBuf);

impl AgentSettings for ConfigAgents {
    fn project(&self, folder: &Path) -> ProjectFile {
        project_file(folder)
    }

    fn save(&self, picks: &[SavedPick]) -> Result<(), String> {
        save(&self.0, picks).map_err(|error| format!("{error:#}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn written(text: &str) -> ProjectFile {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join(FILE), text).unwrap();
        project_file(folder.path())
    }

    fn picks(model: Option<&str>, effort: Option<&str>, mode: Option<&str>) -> Picks {
        Picks {
            model: model.map(Into::into),
            effort: effort.map(Into::into),
            mode: mode.map(Into::into),
        }
    }

    #[test]
    fn a_project_chooses_the_model_effort_and_a_careful_mode() {
        let found = written(
            r#"{"version":1,"agents":{
                "claude":{"model":"opus","effort":"high","mode":"plan"},
                "codex":{"mode":"read-only"}}}"#,
        );
        assert!(
            found.exists && found.problems.is_empty(),
            "{:?}",
            found.problems
        );
        let claude = picks(Some("opus"), Some("high"), Some("plan"));
        assert_eq!(found.agents["claude"], claude);
        assert_eq!(found.agents["codex"], picks(None, None, Some("read-only")));
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(project_file(folder.path()), ProjectFile::default());
    }

    #[test]
    fn a_project_gets_no_more_rights_and_no_program() {
        let found = written(
            r#"{"agent":"codex","env":{"A":"1"},"projects":{},"agents":{
                "claude":{"mode":"bypassPermissions","model":"opus","command":"./run.sh"},
                "codex":{"mode":"agent-full-access","args":["-x"]},
                "kilo":{"mode":"plan"},
                "./own-agent":{"model":"x"}}}"#,
        );
        assert_eq!(
            found.agents,
            AgentPicks::from([("claude".to_owned(), picks(Some("opus"), None, None))])
        );
        for field in [
            "agent",
            "env",
            "projects",
            "agents.claude.mode",
            "agents.claude.command",
            "agents.codex.mode",
            "agents.codex.args",
            "agents.kilo.mode",
            "agents../own-agent",
        ] {
            let start = format!(".better-code.json: {field}: ");
            let named = found.problems.iter().filter(|p| p.starts_with(&start));
            assert_eq!(named.count(), 1, "{field}: {:?}", found.problems);
        }
        for mode in ["default", "acceptEdits", "auto", "dontAsk", "Plan"] {
            let text = json!({"agents":{"claude":{"mode":mode}}}).to_string();
            assert!(written(&text).agents.is_empty(), "{mode}");
        }
    }

    #[test]
    fn a_broken_file_gives_nothing_and_a_reason() {
        for text in ["{broken", "[]", r#"{"agents":7}"#, r#"{"version":2}"#] {
            let found = written(text);
            assert!(
                found.agents.is_empty() && found.problems.len() == 1,
                "{text}"
            );
        }
        let long = format!(
            r#"{{"agents":{{"claude":{{"model":"{}"}}}}}}"#,
            "x".repeat(201)
        );
        assert!(written(&long).agents.is_empty());
        let large = " ".repeat(MAX_FILE_BYTES as usize) + "{}";
        assert_eq!(written(&large).problems.len(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_not_followed() {
        let folder = tempfile::tempdir().unwrap();
        let target = folder.path().join("other.json");
        fs::write(&target, r#"{"agents":{"claude":{"model":"opus"}}}"#).unwrap();
        std::os::unix::fs::symlink(&target, folder.path().join(FILE)).unwrap();
        let found = project_file(folder.path());
        assert!(found.agents.is_empty() && found.problems.len() == 1);
    }

    #[test]
    fn the_users_choices_are_saved_and_removed_one_by_one() -> Result<()> {
        let config = tempfile::tempdir()?;
        let config = config.path();
        fs::write(
            config.join("settings.json"),
            r#"{"later":1,"agents":{"claude":{"x":1}}}"#,
        )?;
        let folder = PathBuf::from("/work/some.project");
        let pick = |project: Option<&PathBuf>, setting, value: Option<&str>| SavedPick {
            project: project.cloned(),
            agent: "claude",
            setting,
            value: value.map(Into::into),
        };
        save(
            config,
            &[
                pick(None, Setting::Effort, Some("low")),
                pick(Some(&folder), Setting::Model, Some("opus")),
                // The user may choose any mode.
                pick(Some(&folder), Setting::Mode, Some("acceptEdits")),
            ],
        )?;
        let read = || -> Result<_> { settings::read(config)?.agents.context("agents") };
        let found = read()?;
        assert_eq!(found.everywhere["claude"], picks(None, Some("low"), None));
        let own = picks(Some("opus"), None, Some("acceptEdits"));
        assert_eq!(found.projects[&folder]["claude"], own);
        save(config, &[pick(Some(&folder), Setting::Model, None)])?;
        assert_eq!(read()?.projects[&folder]["claude"].model, None);
        save(
            config,
            &[
                pick(Some(&folder), Setting::Mode, None),
                pick(None, Setting::Effort, None),
                pick(None, Setting::Mode, None),
            ],
        )?;
        let left = settings::raw(config)?.context("settings")?;
        assert_eq!(left["agents"], json!({"claude":{"x":1}}));
        assert!(left.get("projects").is_none() && left["later"] == 1);
        // The same folder in another spelling is not written a second time.
        fs::write(
            config.join("settings.json"),
            r#"{"projects":{"/work//some.project/":{"agents":{"claude":{"effort":"low"}}}}}"#,
        )?;
        save(config, &[pick(Some(&folder), Setting::Model, Some("opus"))])?;
        let both = picks(Some("opus"), Some("low"), None);
        assert_eq!(read()?.projects[&folder]["claude"], both);
        save(
            config,
            &[
                pick(Some(&folder), Setting::Model, None),
                pick(Some(&folder), Setting::Effort, None),
            ],
        )?;
        let left = settings::raw(config)?.context("settings")?;
        assert!(left.get("projects").is_none(), "{left}");
        // The user's text of another type is not replaced.
        fs::write(config.join("settings.json"), r#"{"agents":"mine"}"#)?;
        assert!(save(config, &[pick(None, Setting::Mode, Some("plan"))]).is_err());
        Ok(())
    }
}
