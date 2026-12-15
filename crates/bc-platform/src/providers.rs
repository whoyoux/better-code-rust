//! Adapters on this machine (PRV-03, PRV-04): Node.js, the installed adapter
//! and its version, the provider's own sign-in status command, installation
//! with pinned lockfiles, and a visible terminal for sign-in commands.
//!
//! Layout under [`agents_dir`]: `v2/<profile id>/` holds one provider's
//! `package.json`, `package-lock.json` and `node_modules`. Installs made by the
//! old `install_agents.py` in the shared `v1/` folder keep working until the
//! provider is installed again.
use anyhow::{Context, Result, bail, ensure};
use bc_engine::{
    CommandLine, InstallPlan, Profile,
    providers::{NODE_MAJOR, NodeCheck, SignIn},
};
use process_wrap::tokio::{CommandWrap, KillOnDrop};
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    sync::{mpsc, oneshot},
};

/// Root of all adapter installs. `BETTER_CODE_AGENTS_DIR` overrides it, e.g.
/// for a trial install that must not touch the user's adapters.
pub fn agents_dir() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("BETTER_CODE_AGENTS_DIR") {
        return Ok(dir.into());
    }
    let base = directories::BaseDirs::new().context("Brak katalogu danych użytkownika.")?;
    Ok(base.data_local_dir().join("BetterCode").join("agents"))
}

/// An installed adapter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Adapter {
    /// Folder with `node_modules`.
    pub root: PathBuf,
    /// The old shared `agents/v1` install.
    pub legacy: bool,
}

impl Adapter {
    /// A file under `node_modules`, given with `/` separators.
    pub fn script(&self, relative: &str) -> PathBuf {
        relative
            .split('/')
            .fold(self.root.join("node_modules"), |path, part| path.join(part))
    }

    /// `version` from the adapter's `package.json`; nothing is executed.
    pub fn version(&self, profile: Profile) -> Option<String> {
        let text =
            std::fs::read_to_string(self.script(profile.package).join("package.json")).ok()?;
        let json: serde_json::Value = serde_json::from_str(&text).ok()?;
        Some(json.get("version")?.as_str()?.to_owned())
    }
}

/// The provider's own install, or the shared v1 install if that is all there is.
pub fn find_adapter(profile: Profile) -> Result<Option<Adapter>> {
    let agents = agents_dir()?;
    Ok([
        (agents.join("v2").join(profile.id), false),
        (agents.join("v1"), true),
    ]
    .into_iter()
    .map(|(root, legacy)| Adapter { root, legacy })
    .find(|adapter| adapter.script(profile.entry).is_file()))
}

/// Node.js 22+ found on this machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    pub program: PathBuf,
    /// As `node --version` prints it, e.g. `v22.12.0`.
    pub version: String,
    /// PATH for child processes, when Node.js was found outside the inherited one (macOS).
    pub(crate) path: Option<OsString>,
}

impl Node {
    pub(crate) fn apply_path(&self, cmd: &mut tokio::process::Command) {
        if let Some(path) = &self.path {
            cmd.env("PATH", path);
        }
    }
}

fn major(version: &str) -> Option<u32> {
    version
        .trim()
        .strip_prefix('v')?
        .split('.')
        .next()?
        .parse()
        .ok()
}

fn node_version(program: &Path) -> Option<String> {
    let mut command = std::process::Command::new(program);
    command
        .arg("--version")
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let output = command.output().ok()?;
    let version = String::from_utf8(output.stdout).ok()?.trim().to_owned();
    (output.status.success() && major(&version).is_some()).then_some(version)
}

/// Finds Node.js and checks its version (runs only `node --version`).
pub fn find_node() -> std::result::Result<Node, NodeCheck> {
    #[cfg(target_os = "macos")]
    let (program, path) = {
        let base = directories::BaseDirs::new().ok_or(NodeCheck::Missing)?;
        let (node, path) = crate::macos_node::resolve(
            base.home_dir(),
            &std::env::var_os("PATH").unwrap_or_default(),
            |candidate| which::which(candidate).is_ok(),
        )
        .map_err(|_| NodeCheck::Missing)?;
        (node, Some(path))
    };
    #[cfg(not(target_os = "macos"))]
    let (program, path) = (which::which("node").map_err(|_| NodeCheck::Missing)?, None);
    let version = node_version(&program).ok_or(NodeCheck::Missing)?;
    if major(&version).is_some_and(|m| m >= NODE_MAJOR) {
        Ok(Node {
            program,
            version,
            path,
        })
    } else {
        Err(NodeCheck::TooOld(version))
    }
}

/// A message for the user when Node.js 22+ is missing.
pub fn node_error(check: NodeCheck) -> anyhow::Error {
    match check {
        NodeCheck::TooOld(version) => anyhow::anyhow!(
            "Better Code wymaga Node.js {NODE_MAJOR}+, a znaleziono {version}. Zainstaluj nowszą wersję z nodejs.org."
        ),
        _ => anyhow::anyhow!(
            "Nie znaleziono Node.js. Zainstaluj Node.js {NODE_MAJOR}+ z nodejs.org."
        ),
    }
}

/// Where the providers' tools keep the account, when not in the usual place.
const ACCOUNT_FOLDERS: [&str; 3] = ["CLAUDE_CONFIG_DIR", "CODEX_HOME", "XDG_DATA_HOME"];

/// Node.js with the adapter's script: the command that serves ACP without
/// the profile's own arguments. A terminal does not inherit our environment, so
/// the command names the folders itself; otherwise it would sign in or out of
/// another account than the one the app uses.
pub fn adapter_command(node: &Node, adapter: &Adapter, profile: Profile) -> CommandLine {
    CommandLine {
        program: node.program.clone(),
        args: vec![adapter.script(profile.entry).to_string_lossy().into_owned()],
        env: ACCOUNT_FOLDERS
            .iter()
            .filter_map(|name| Some((name.to_string(), std::env::var(name).ok()?)))
            .filter(|(_, folder)| !folder.is_empty())
            .collect(),
        cwd: None,
    }
}

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// No console window, killed with its process tree when dropped.
pub(crate) fn hidden(command: &mut CommandWrap) {
    command.wrap(KillOnDrop);
    #[cfg(windows)]
    {
        use process_wrap::tokio::{CreationFlags, JobObject};
        command
            .wrap(CreationFlags(CREATE_NO_WINDOW))
            .wrap(JobObject);
    }
    #[cfg(unix)]
    command.wrap(process_wrap::tokio::ProcessGroup::leader());
}

/// Asks the provider's own CLI whether the user is signed in. Its output is
/// read only for the signal named by the profile and then dropped.
pub async fn sign_in(node: &Node, adapter: &Adapter, profile: Profile) -> SignIn {
    let check = profile.sign_in;
    let script = adapter.script(check.script);
    if !script.is_file() {
        return SignIn::Unknown("Brak polecenia stanu logowania w instalacji adaptera.".into());
    }
    let mut command = CommandWrap::with_new(&node.program, |cmd| {
        node.apply_path(cmd);
        cmd.arg(&script)
            .args(check.args)
            .current_dir(&adapter.root)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
    });
    hidden(&mut command);
    let child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            return SignIn::Unknown(format!("Nie udało się sprawdzić logowania: {error}."));
        }
    };
    match tokio::time::timeout(
        Duration::from_secs(20),
        Box::into_pin(child.wait_with_output()),
    )
    .await
    {
        Ok(Ok(output)) => check.reply.read(
            output.status.code(),
            &String::from_utf8_lossy(&output.stdout),
            &String::from_utf8_lossy(&output.stderr),
        ),
        Ok(Err(error)) => SignIn::Unknown(format!("Nie udało się sprawdzić logowania: {error}.")),
        Err(_) => {
            SignIn::Unknown("Polecenie stanu logowania nie odpowiedziało w ciągu 20 s.".into())
        }
    }
}

/// Pinned `package.json` and `package-lock.json`, shared by the UI and CLI installers.
pub fn manifest(profile: Profile) -> Option<(&'static str, &'static str)> {
    Some(match profile.id {
        "claude" => (
            include_str!("../../../scripts/agents/claude/package.json"),
            include_str!("../../../scripts/agents/claude/package-lock.json"),
        ),
        "codex" => (
            include_str!("../../../scripts/agents/codex/package.json"),
            include_str!("../../../scripts/agents/codex/package-lock.json"),
        ),
        "kilo" => (
            include_str!("../../../scripts/agents/kilo/package.json"),
            include_str!("../../../scripts/agents/kilo/package-lock.json"),
        ),
        _ => return None,
    })
}

/// The pinned `package.json` of a provider, for checks against its profile.
pub fn pinned_package(profile: Profile) -> Option<&'static str> {
    manifest(profile).map(|(package, _)| package)
}

fn find_npm(node: &Node) -> Option<PathBuf> {
    let name = if cfg!(windows) { "npm.cmd" } else { "npm" };
    let beside = node.program.parent()?.join(name);
    if beside.is_file() {
        return Some(beside);
    }
    match &node.path {
        Some(path) => which::which_in(name, Some(path), ".").ok(),
        None => which::which(name).ok(),
    }
}

fn staging(target: &Path) -> PathBuf {
    target.with_extension("staging")
}

/// The command [`install`] runs, to confirm with the user first.
pub fn install_plan(profile: Profile) -> Result<InstallPlan> {
    ensure!(
        manifest(profile).is_some(),
        "Brak przypiętych wersji adaptera {}.",
        profile.name
    );
    let node = find_node().map_err(node_error)?;
    let npm = find_npm(&node).with_context(|| {
        format!("Nie znaleziono npm. Zainstaluj Node.js {NODE_MAJOR}+ z nodejs.org (npm jest w zestawie).")
    })?;
    let target = agents_dir()?.join("v2").join(profile.id);
    Ok(InstallPlan {
        profile,
        command: CommandLine {
            program: npm,
            args: ["ci", "--ignore-scripts", "--no-audit", "--no-fund"]
                .map(String::from)
                .to_vec(),
            env: Vec::new(),
            cwd: Some(staging(&target)),
        },
        target,
    })
}

fn is_network_error(line: &str) -> bool {
    [
        "ENOTFOUND",
        "EAI_AGAIN",
        "ECONNREFUSED",
        "ECONNRESET",
        "ETIMEDOUT",
        "ENETUNREACH",
        "EHOSTUNREACH",
        "network request",
        "code ENETWORK",
    ]
    .iter()
    .any(|code| line.contains(code))
}

/// Writes the pinned files to the staging folder, runs `npm ci` there and
/// moves the result to `plan.target` only when it succeeded. Output lines go
/// to `output`. `cancel` (or dropping its sender) stops npm and cleans up.
pub async fn install(
    plan: InstallPlan,
    output: mpsc::Sender<String>,
    mut cancel: oneshot::Receiver<()>,
) -> Result<()> {
    let (package, lock) = manifest(plan.profile).context("Brak przypiętych wersji adaptera.")?;
    let staging = plan
        .command
        .cwd
        .clone()
        .context("Brak katalogu instalacji.")?;
    ensure!(
        staging == self::staging(&plan.target),
        "Nieprawidłowy plan instalacji."
    );
    let node = find_node().map_err(node_error)?;
    prepare(&staging, package, lock)?;
    let result = run_npm(&plan.command, &node, &output, &mut cancel).await;
    let result = result.and_then(|()| {
        ensure!(
            staging
                .join("node_modules")
                .join(plan.profile.entry)
                .is_file(),
            "npm zakończył pracę, ale brakuje pliku adaptera {}.",
            plan.profile.entry
        );
        replace(&staging, &plan.target)
    });
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&staging);
    }
    result
}

/// A clean staging folder with the pinned files.
fn prepare(staging: &Path, package: &str, lock: &str) -> Result<()> {
    if staging.exists() {
        std::fs::remove_dir_all(staging).with_context(|| {
            format!(
                "Nie można usunąć poprzedniej próby instalacji {}.",
                staging.display()
            )
        })?;
    }
    std::fs::create_dir_all(staging)
        .with_context(|| format!("Nie można utworzyć katalogu {}.", staging.display()))?;
    std::fs::write(staging.join("package.json"), package)?;
    std::fs::write(staging.join("package-lock.json"), lock)?;
    Ok(())
}

/// Puts the staged install in place; an older one is kept until then.
fn replace(staging: &Path, target: &Path) -> Result<()> {
    let old = target.with_extension("old");
    if old.exists() {
        std::fs::remove_dir_all(&old)
            .with_context(|| format!("Nie można usunąć {}.", old.display()))?;
    }
    if target.exists() {
        std::fs::rename(target, &old).with_context(|| {
            format!(
                "Nie można zastąpić {}. Zamknij rozmowy z tym dostawcą i spróbuj ponownie.",
                target.display()
            )
        })?;
    }
    if let Err(error) = std::fs::rename(staging, target) {
        if old.exists() {
            let _ = std::fs::rename(&old, target);
        }
        return Err(error)
            .with_context(|| format!("Nie można przenieść instalacji do {}.", target.display()));
    }
    let _ = std::fs::remove_dir_all(&old);
    Ok(())
}

async fn run_npm(
    command: &CommandLine,
    node: &Node,
    output: &mpsc::Sender<String>,
    cancel: &mut oneshot::Receiver<()>,
) -> Result<()> {
    let mut npm = CommandWrap::with_new(&command.program, |cmd| {
        node.apply_path(cmd);
        cmd.args(&command.args)
            .envs(command.env.iter().map(|(k, v)| (k, v)))
            .current_dir(command.cwd.as_deref().unwrap_or(Path::new(".")))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
    });
    hidden(&mut npm);
    let mut child = npm.spawn().with_context(|| {
        format!("Nie udało się uruchomić npm. Zainstaluj Node.js {NODE_MAJOR}+ z nodejs.org.")
    })?;
    let (lines_tx, mut lines) = mpsc::channel(64);
    forward(
        child.stdout().take().context("Brak stdout")?,
        lines_tx.clone(),
    );
    forward(child.stderr().take().context("Brak stderr")?, lines_tx);
    let mut network = false;
    loop {
        tokio::select! {
            _ = &mut *cancel => {
                let _ = child.start_kill();
                let _ = child.wait().await;
                bail!("Anulowano instalację.");
            }
            line = lines.recv() => match line {
                Some(line) => {
                    network |= is_network_error(&line);
                    let _ = output.send(line).await;
                }
                None => break,
            },
        }
    }
    let status = tokio::select! {
        _ = &mut *cancel => {
            let _ = child.start_kill();
            let _ = child.wait().await;
            bail!("Anulowano instalację.");
        }
        status = child.wait() => status?,
    };
    if status.success() {
        return Ok(());
    }
    if network {
        bail!(
            "Brak połączenia z rejestrem npm (registry.npmjs.org). Sprawdź internet lub proxy i spróbuj ponownie."
        );
    }
    bail!("npm ci zakończył się błędem ({status}). Szczegóły są w dzienniku instalacji.")
}

fn forward(
    stream: impl tokio::io::AsyncRead + Unpin + Send + 'static,
    lines: mpsc::Sender<String>,
) {
    tokio::spawn(async move {
        let mut reader = BufReader::new(stream).lines();
        while let Ok(Some(line)) = reader.next_line().await {
            if lines.send(line).await.is_err() {
                break;
            }
        }
    });
}

/// Opens a visible system terminal that runs `command` exactly. `Ok(false)`:
/// no terminal was found and the user has to run it.
///
/// Windows: `start` opens a new console with a one-time `.cmd` script that
/// runs the command, deletes itself and leaves the window open.
#[cfg(windows)]
pub fn open_terminal(command: &CommandLine) -> Result<bool> {
    use std::os::windows::process::CommandExt;
    let script = std::env::temp_dir().join(format!(
        "better-code-{}-{}.cmd",
        std::process::id(),
        bc_engine::store::now()
    ));
    std::fs::write(&script, windows_script(command)?)?;
    let path = script.to_string_lossy();
    ensure!(
        !path.contains(['"', '%']),
        "Nieobsługiwana ścieżka katalogu tymczasowego."
    );
    let mut cmd = std::process::Command::new("cmd.exe");
    cmd.raw_arg(format!(
        "/d /c start \"Better Code\" cmd.exe /d /k \"{path}\""
    ))
    .envs(command.env.iter().map(|(k, v)| (k, v)))
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null())
    .creation_flags(CREATE_NO_WINDOW);
    if let Some(cwd) = &command.cwd {
        cmd.current_dir(cwd);
    }
    let status = cmd
        .status()
        .context("Nie udało się otworzyć okna terminala.")?;
    ensure!(status.success(), "Nie udało się otworzyć okna terminala.");
    Ok(true)
}

/// Opens Terminal.app with a one-time script that runs `command` exactly.
#[cfg(target_os = "macos")]
pub fn open_terminal(command: &CommandLine) -> Result<bool> {
    use std::os::unix::fs::PermissionsExt;
    let script = std::env::temp_dir().join(format!(
        "better-code-{}-{}.command",
        std::process::id(),
        bc_engine::store::now()
    ));
    std::fs::write(&script, unix_script(command)?)?;
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700))?;
    let status = std::process::Command::new("open")
        .args(["-a", "Terminal"])
        .arg(&script)
        .status()
        .context("Nie udało się otworzyć aplikacji Terminal.")?;
    ensure!(
        status.success(),
        "Nie udało się otworzyć aplikacji Terminal."
    );
    Ok(true)
}

/// Tries the usual terminal emulators. `Ok(false)`: none found; show the command.
#[cfg(all(unix, not(target_os = "macos")))]
pub fn open_terminal(command: &CommandLine) -> Result<bool> {
    const TERMINALS: [(&str, &[&str]); 7] = [
        ("x-terminal-emulator", &["-e"]),
        ("gnome-terminal", &["--"]),
        ("konsole", &["-e"]),
        ("xfce4-terminal", &["-x"]),
        ("kitty", &[]),
        ("alacritty", &["-e"]),
        ("xterm", &["-e"]),
    ];
    for (name, flags) in TERMINALS {
        let Ok(terminal) = which::which(name) else {
            continue;
        };
        let mut cmd = std::process::Command::new(terminal);
        cmd.args(flags)
            .arg(&command.program)
            .args(&command.args)
            .envs(command.env.iter().map(|(k, v)| (k, v)));
        if let Some(cwd) = &command.cwd {
            cmd.current_dir(cwd);
        }
        if cmd.spawn().is_ok() {
            return Ok(true);
        }
    }
    Ok(false)
}

/// A batch script that runs the command with every part quoted and then
/// deletes itself. Characters cmd.exe would read even inside quotes are
/// refused; `%` is escaped.
#[cfg(any(windows, test))]
fn windows_script(command: &CommandLine) -> Result<String> {
    let program = command.program.to_string_lossy();
    let mut line = String::new();
    for part in std::iter::once(program.as_ref()).chain(command.args.iter().map(String::as_str)) {
        ensure!(
            !part.contains(['"', '\r', '\n']),
            "Tego polecenia nie można bezpiecznie uruchomić w oknie cmd. Uruchom je samodzielnie."
        );
        if !line.is_empty() {
            line.push(' ');
        }
        line.push('"');
        line.push_str(&part.replace('%', "%%"));
        line.push('"');
    }
    Ok(format!(
        "@echo off\r\nchcp 65001 >nul\r\n{line}\r\n(goto) 2>nul & del \"%~f0\"\r\n"
    ))
}

/// A `.command` script for Terminal.app that deletes itself and runs the command.
#[cfg(any(target_os = "macos", test))]
fn unix_script(command: &CommandLine) -> Result<String> {
    let quote = |text: &str| format!("'{}'", text.replace('\'', r"'\''"));
    let mut script = String::from("#!/bin/sh\nrm -f \"$0\"\n");
    if let Some(cwd) = &command.cwd {
        script.push_str(&format!("cd {} || exit 1\n", quote(&cwd.to_string_lossy())));
    }
    for (key, value) in &command.env {
        ensure!(
            !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'),
            "Nieprawidłowa nazwa zmiennej środowiskowej."
        );
        script.push_str(&format!("export {key}={}\n", quote(value)));
    }
    script.push_str("exec ");
    script.push_str(&quote(&command.program.to_string_lossy()));
    for arg in &command.args {
        script.push(' ');
        script.push_str(&quote(arg));
    }
    script.push('\n');
    Ok(script)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(program: &str, args: &[&str]) -> CommandLine {
        CommandLine {
            program: program.into(),
            args: args.iter().map(|a| a.to_string()).collect(),
            env: vec![("KILO_CLIENT".into(), "acp".into())],
            cwd: None,
        }
    }

    #[test]
    fn versions_compare_by_major() {
        assert_eq!(major("v22.12.0"), Some(22));
        assert_eq!(major("v8.1.0\n"), Some(8));
        assert_eq!(major("22.1.0"), None);
    }

    #[test]
    fn windows_script_quotes_every_part_and_escapes_percent() {
        let script = windows_script(&command(
            r"C:\Program Files\nodejs\node.exe",
            &[r"C:\Users\A & B\index.js", "--cli", "100%"],
        ))
        .unwrap();
        assert_eq!(
            script,
            "@echo off\r\nchcp 65001 >nul\r\n\"C:\\Program Files\\nodejs\\node.exe\" \"C:\\Users\\A & B\\index.js\" \"--cli\" \"100%%\"\r\n(goto) 2>nul & del \"%~f0\"\r\n"
        );
        assert!(windows_script(&command("node", &["a\"b"])).is_err());
        assert!(windows_script(&command("node", &["a\nb"])).is_err());
    }

    #[test]
    fn terminal_script_quotes_for_the_shell() {
        let mut login = command("/opt/node", &["it's", "auth"]);
        login.cwd = Some("/tmp/a b".into());
        assert_eq!(
            unix_script(&login).unwrap(),
            "#!/bin/sh\nrm -f \"$0\"\ncd '/tmp/a b' || exit 1\nexport KILO_CLIENT='acp'\nexec '/opt/node' 'it'\\''s' 'auth'\n"
        );
        login.env = vec![("A;B".into(), "x".into())];
        assert!(unix_script(&login).is_err());
    }

    #[test]
    fn staging_is_replaced_atomically_and_failures_keep_the_old_install() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("v2").join("kilo");
        let staging = staging(&target);
        prepare(&staging, "{\"a\":1}", "{\"b\":2}").unwrap();
        std::fs::write(staging.join("stale"), "x").unwrap();
        // A second attempt starts clean.
        prepare(&staging, "{\"a\":1}", "{\"b\":2}").unwrap();
        assert!(!staging.join("stale").exists());
        assert_eq!(
            std::fs::read_to_string(staging.join("package-lock.json")).unwrap(),
            "{\"b\":2}"
        );
        replace(&staging, &target).unwrap();
        assert!(target.join("package.json").is_file() && !staging.exists());

        // Repair: the new install replaces the old one, and nothing is left over.
        prepare(&staging, "{\"a\":3}", "{}").unwrap();
        replace(&staging, &target).unwrap();
        assert_eq!(
            std::fs::read_to_string(target.join("package.json")).unwrap(),
            "{\"a\":3}"
        );
        assert!(!target.with_extension("old").exists());

        // A missing staging folder fails and keeps the current install.
        assert!(replace(&staging, &target).is_err());
        assert!(target.join("package.json").is_file());
    }

    #[test]
    fn npm_network_errors_are_recognised() {
        assert!(is_network_error("npm error code ENOTFOUND"));
        assert!(is_network_error(
            "npm error network request to https://registry.npmjs.org/x failed"
        ));
        assert!(!is_network_error("npm error code EINTEGRITY"));
    }

    #[test]
    fn every_pinned_package_installs_with_scripts_disabled() {
        for id in ["claude", "codex", "kilo"] {
            let profile = Profile {
                id,
                ..test_profile()
            };
            let (package, lock) = manifest(profile).unwrap();
            let package: serde_json::Value = serde_json::from_str(package).unwrap();
            let lock: serde_json::Value = serde_json::from_str(lock).unwrap();
            assert_eq!(package["private"], true);
            assert_eq!(package["name"], format!("better-code-agent-{id}"));
            assert_eq!(lock["lockfileVersion"], 3);
            assert_eq!(
                lock["packages"][""]["dependencies"],
                package["dependencies"]
            );
        }
    }

    type Ran = (Result<()>, Vec<String>, PathBuf, tempfile::TempDir);

    /// Node.js stands in for npm: no network, real process and cleanup.
    /// `None` when this machine has no Node.js 22+.
    async fn fake_npm(script: &str, cancel_after: Option<Duration>) -> Option<Ran> {
        let Ok(node) = find_node() else {
            eprintln!("skipped: no Node.js {NODE_MAJOR}+");
            return None;
        };
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("v2").join("kilo");
        let plan = InstallPlan {
            profile: Profile {
                id: "kilo",
                ..test_profile()
            },
            command: CommandLine {
                program: node.program,
                args: vec!["-e".into(), script.into()],
                env: Vec::new(),
                cwd: Some(staging(&target)),
            },
            target: target.clone(),
        };
        let (lines, mut output) = mpsc::channel(16);
        let (cancel, cancelled) = oneshot::channel::<()>();
        let mut cancel = Some(cancel);
        let run = tokio::spawn(install(plan, lines, cancelled));
        let first = output.recv().await.unwrap();
        if let Some(delay) = cancel_after {
            tokio::time::sleep(delay).await;
            cancel.take().unwrap().send(()).unwrap();
        }
        let result = run.await.unwrap();
        drop(cancel);
        let mut seen = vec![first];
        while let Ok(line) = output.try_recv() {
            seen.push(line);
        }
        Some((result, seen, target, dir))
    }

    #[tokio::test]
    async fn cancel_stops_the_installer_and_removes_staging() {
        let Some((result, lines, target, _dir)) = fake_npm(
            "console.log('fetching'); setTimeout(() => {}, 60000)",
            Some(Duration::from_millis(200)),
        )
        .await
        else {
            return;
        };
        assert_eq!(
            format!("{:#}", result.unwrap_err()),
            "Anulowano instalację."
        );
        assert_eq!(lines, ["fetching"]);
        assert!(!staging(&target).exists() && !target.exists());
    }

    #[tokio::test]
    async fn failed_npm_reports_network_and_leaves_nothing() {
        let Some((result, lines, target, _dir)) = fake_npm(
            "console.error('npm error code ECONNREFUSED'); process.exit(1)",
            None,
        )
        .await
        else {
            return;
        };
        assert!(format!("{:#}", result.unwrap_err()).contains("Brak połączenia z rejestrem npm"));
        assert_eq!(lines, ["npm error code ECONNREFUSED"]);
        assert!(!staging(&target).exists() && !target.exists());

        // npm "succeeds" without the adapter: refused, nothing moved in place.
        let (result, _, target, _dir) = fake_npm("console.log('added 0 packages')", None)
            .await
            .unwrap();
        assert!(format!("{:#}", result.unwrap_err()).contains("brakuje pliku adaptera"));
        assert!(!staging(&target).exists() && !target.exists());
    }

    fn test_profile() -> Profile {
        Profile {
            name: "Test",
            id: "test",
            package: "test",
            model_env: "UNSET",
            entry: "test/index.js",
            args: &[],
            env: &[],
            stdin_keepalive: false,
            sign_in: bc_engine::SignInCheck {
                script: "test/index.js",
                args: &[],
                reply: bc_engine::SignInReply::CredentialCount,
            },
            cli_logout: &[],
        }
    }
}
