//! Adapters on this machine (PRV-03, PRV-04, PRV-12): the installed adapter and
//! its version, Node.js for the one that needs it, the provider's own sign-in
//! status command, installation of pinned files after the user confirmed them,
//! and a visible terminal for sign-in commands.
//!
//! Layout under [`agents_dir`]: `v2/<profile id>/` holds one provider: its own
//! program (see `native.rs`), or `package.json`, `package-lock.json` and
//! `node_modules` from npm. Claude and Kilo Code installed with npm by older
//! versions keep working until they are installed again, and so do installs
//! made by the old `install_agents.py` in the shared `v1/` folder.
pub use crate::node::{Node, find_node};
use crate::{native, updates::client};
use anyhow::{Context, Result, anyhow, bail, ensure};
use bc_engine::{
    CommandLine, InstallEvent, InstallFile, InstallPlan, InstallStage, Installable, Profile,
    providers::{NODE_MAJOR, NodeCheck, SignIn},
};
use bc_i18n::platform as t;
use process_wrap::tokio::{CommandWrap, KillOnDrop};
use std::{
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
    let base = directories::BaseDirs::new().context(t::no_user_data_folder())?;
    Ok(base.data_local_dir().join("BetterCode").join("agents"))
}

/// An installed adapter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Adapter {
    /// Folder with the provider's program or with `node_modules`.
    pub root: PathBuf,
    /// The old shared `agents/v1` install.
    pub legacy: bool,
    /// The provider's own program in `root`. `None`: scripts run by Node.js.
    pub program: Option<PathBuf>,
}

impl Adapter {
    fn script(&self, relative: &str) -> PathBuf {
        relative
            .split('/')
            .fold(self.root.join("node_modules"), |path, part| path.join(part))
    }

    /// The file that serves ACP.
    pub fn entry(&self, profile: Profile) -> PathBuf {
        self.program
            .clone()
            .unwrap_or_else(|| self.script(profile.entry))
    }

    /// What starts `script` of the npm package, or the provider's own program,
    /// which takes the same arguments.
    pub(crate) fn command(&self, node: Option<&Node>, script: &str) -> CommandLine {
        let (program, args) = match (&self.program, node) {
            (Some(program), _) => (program.clone(), Vec::new()),
            (None, node) => (
                node.map_or_else(|| "node".into(), |node| node.program.clone()),
                vec![self.script(script).to_string_lossy().into_owned()],
            ),
        };
        CommandLine {
            program,
            args,
            ..CommandLine::default()
        }
    }

    /// Kilo's npm start script points the program at the files beside it. Our
    /// direct start does the same. A value the user exported wins.
    pub(crate) fn resources(&self) -> Option<(&'static str, PathBuf)> {
        const VARIABLE: &str = "KILO_TREE_SITTER_WASM_DIR";
        let folder = self.program.as_ref()?.parent()?.join("tree-sitter");
        (folder.join("tree-sitter.wasm").is_file() && std::env::var_os(VARIABLE).is_none())
            .then_some((VARIABLE, folder))
    }

    /// The installed version, read from a file; nothing is executed.
    pub fn version(&self, profile: Profile) -> Option<String> {
        if self.program.is_some() {
            return native::installed_version(&self.root);
        }
        let text =
            std::fs::read_to_string(self.script(profile.package).join("package.json")).ok()?;
        let json: serde_json::Value = serde_json::from_str(&text).ok()?;
        Some(json.get("version")?.as_str()?.to_owned())
    }
}

/// The provider's own install, or the shared v1 install if that is all there is.
pub fn find_adapter(profile: Profile) -> Result<Option<Adapter>> {
    Ok(find_adapter_in(&agents_dir()?, profile))
}

fn find_adapter_in(agents: &Path, profile: Profile) -> Option<Adapter> {
    let root = agents.join("v2").join(profile.id);
    if let Some(program) = native::program(profile.id).map(|name| root.join(name))
        && program.is_file()
    {
        return Some(Adapter {
            root,
            legacy: false,
            program: Some(program),
        });
    }
    [(root, false), (agents.join("v1"), true)]
        .into_iter()
        .map(|(root, legacy)| Adapter {
            root,
            legacy,
            program: None,
        })
        .find(|adapter| adapter.script(profile.entry).is_file())
}

/// What a provider has here, and the Node.js it runs on (`None`: it needs none).
pub struct Runtime {
    pub adapter: Option<Adapter>,
    pub node: std::result::Result<Option<Node>, NodeCheck>,
}

pub fn runtime(profile: Profile) -> Result<Runtime> {
    Ok(choose(
        find_adapter(profile)?,
        native::release(profile.id).is_some(),
        find_node,
    ))
}

/// Node.js is looked for only when it is needed. An npm install that lost its
/// Node.js counts as missing if the provider's own program can replace it.
fn choose(
    adapter: Option<Adapter>,
    has_program: bool,
    find_node: impl FnOnce() -> std::result::Result<Node, NodeCheck>,
) -> Runtime {
    let needs_node = match &adapter {
        Some(adapter) => adapter.program.is_none(),
        None => !has_program,
    };
    if !needs_node {
        return Runtime {
            adapter,
            node: Ok(None),
        };
    }
    match find_node() {
        Ok(node) => Runtime {
            adapter,
            node: Ok(Some(node)),
        },
        Err(_) if has_program => Runtime {
            adapter: None,
            node: Ok(None),
        },
        Err(check) => Runtime {
            adapter,
            node: Err(check),
        },
    }
}

/// A message for the user when Node.js 22+ is missing.
pub fn node_error(check: NodeCheck) -> anyhow::Error {
    match check {
        NodeCheck::TooOld(version) => anyhow!(t::node_too_old(NODE_MAJOR, &version)),
        _ => anyhow!(t::node_missing(NODE_MAJOR)),
    }
}

/// Where the providers' tools keep the account, when not in the usual place.
const ACCOUNT_FOLDERS: [&str; 3] = ["CLAUDE_CONFIG_DIR", "CODEX_HOME", "XDG_DATA_HOME"];

/// The command that serves ACP without the profile's own arguments. A terminal
/// does not inherit our environment, so the command names the folders itself;
/// otherwise it would sign in or out of another account than the app uses.
pub fn adapter_command(node: Option<&Node>, adapter: &Adapter, profile: Profile) -> CommandLine {
    CommandLine {
        env: ACCOUNT_FOLDERS
            .iter()
            .filter_map(|name| Some((name.to_string(), std::env::var(name).ok()?)))
            .filter(|(_, folder)| !folder.is_empty())
            .collect(),
        ..adapter.command(node, profile.entry)
    }
}

#[cfg(windows)]
pub(crate) const CREATE_NO_WINDOW: u32 = 0x0800_0000;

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
pub async fn sign_in(node: Option<&Node>, adapter: &Adapter, profile: Profile) -> SignIn {
    let check = profile.sign_in;
    if adapter.program.is_none() && !adapter.script(check.script).is_file() {
        return SignIn::Unknown(t::no_status_command().into());
    }
    let start = adapter.command(node, check.script);
    let mut command = CommandWrap::with_new(&start.program, |cmd| {
        if let Some(node) = node {
            node.apply_path(cmd);
        }
        cmd.args(&start.args)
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
            return SignIn::Unknown(t::sign_in_unchecked(&error));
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
        Ok(Err(error)) => SignIn::Unknown(t::sign_in_unchecked(&error)),
        Err(_) => SignIn::Unknown(t::status_timeout().into()),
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

fn lock_file(target: &Path) -> PathBuf {
    target.with_extension("lock")
}

/// Bytes of the Codex packages for one computer, which the lock file does not
/// tell. Measured for the pinned version; a test notices a new one.
const CODEX_SIZES: (&str, [(&str, &str, u64); 6]) = (
    "2.14.1",
    [
        ("darwin", "arm64", 143_912_443),
        ("darwin", "x64", 155_070_137),
        ("win32", "arm64", 156_950_196),
        ("win32", "x64", 168_483_564),
        ("linux", "arm64", 161_530_295),
        ("linux", "x64", 159_130_825),
    ],
);

/// This computer as npm names it.
fn npm_platform() -> (&'static str, &'static str) {
    let os = match std::env::consts::OS {
        "macos" => "darwin",
        "windows" => "win32",
        other => other,
    };
    let cpu = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        "x86_64" => "x64",
        other => other,
    };
    (os, cpu)
}

/// The packages `npm ci` downloads on this computer, from the pinned lock file.
fn npm_files(lock: &str, os: &str, cpu: &str) -> Result<Vec<InstallFile>> {
    let lock: serde_json::Value = serde_json::from_str(lock)?;
    let packages = lock["packages"]
        .as_object()
        .context(t::no_pinned_versions())?;
    let fits = |list: &serde_json::Value, own: &str| {
        list.as_array()
            .is_none_or(|list| list.iter().any(|value| value == own))
    };
    packages
        .iter()
        .filter(|(path, package)| {
            !path.is_empty() && fits(&package["os"], os) && fits(&package["cpu"], cpu)
        })
        .map(|(_, package)| {
            let text = |key: &str| package[key].as_str().context(t::no_pinned_versions());
            Ok(InstallFile {
                url: text("resolved")?.to_owned(),
                checksum: text("integrity")?.to_owned(),
            })
        })
        .collect()
}

/// Everything [`install`] downloads and runs, to confirm with the user first.
/// Nothing is downloaded or written here.
pub fn install_plan(profile: Profile) -> Result<InstallPlan> {
    let target = agents_dir()?.join("v2").join(profile.id);
    if let Some(release) = native::release(profile.id) {
        return Ok(release.plan(Installable::Provider(profile), target));
    }
    let (package, lock) =
        manifest(profile).with_context(|| t::no_pinned_versions_for(profile.name))?;
    let node = find_node().map_err(node_error)?;
    let npm = find_npm(&node).with_context(|| t::npm_missing(NODE_MAJOR))?;
    let package: serde_json::Value = serde_json::from_str(package)?;
    let version = package["dependencies"][profile.package]
        .as_str()
        .context(t::no_pinned_versions())?
        .to_owned();
    let (os, cpu) = npm_platform();
    let size = CODEX_SIZES
        .1
        .iter()
        .find(|size| profile.id == "codex" && (size.0, size.1) == (os, cpu))
        .map_or(0, |size| size.2);
    Ok(InstallPlan {
        program: Installable::Provider(profile),
        publisher: match profile.id {
            "claude" => "Agent Client Protocol, Anthropic",
            "codex" => "Agent Client Protocol, OpenAI",
            _ => "Kilo Code",
        },
        page: format!(
            "https://www.npmjs.com/package/{}/v/{version}",
            profile.package
        ),
        version,
        files: npm_files(lock, os, cpu)?,
        size,
        command: Some(CommandLine {
            program: npm,
            args: ["ci", "--ignore-scripts", "--no-audit", "--no-fund"]
                .map(String::from)
                .to_vec(),
            env: Vec::new(),
            cwd: Some(staging(&target)),
        }),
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

/// Carries out exactly the confirmed plan: downloads and checks the files in
/// folders next to `plan.target` and replaces it only when everything
/// succeeded. `cancel` (or dropping its sender) stops and cleans up.
pub async fn install(
    plan: InstallPlan,
    events: mpsc::Sender<InstallEvent>,
    cancel: oneshot::Receiver<()>,
) -> Result<()> {
    let Installable::Provider(profile) = plan.program else {
        bail!(t::invalid_plan());
    };
    install_current(install_plan(profile)?, plan, events, cancel).await
}

/// Refuses a plan that is not the `current` one: the user confirmed another.
pub(crate) async fn install_current(
    current: InstallPlan,
    plan: InstallPlan,
    events: mpsc::Sender<InstallEvent>,
    cancel: oneshot::Receiver<()>,
) -> Result<()> {
    ensure!(
        (&current.files, &current.command, &current.target)
            == (&plan.files, &plan.command, &plan.target),
        t::invalid_plan()
    );
    carry_out(plan, events, cancel).await
}

async fn carry_out(
    plan: InstallPlan,
    events: mpsc::Sender<InstallEvent>,
    mut cancel: oneshot::Receiver<()>,
) -> Result<()> {
    let staging = staging(&plan.target);
    let parent = plan.target.parent().context(t::no_install_folder())?;
    std::fs::create_dir_all(parent).with_context(|| t::folder_not_created(parent.display()))?;
    // Held until the end; another window of the application may install, too.
    let lock = std::fs::File::create(lock_file(&plan.target))
        .with_context(|| t::folder_not_created(parent.display()))?;
    ensure!(lock.try_lock().is_ok(), t::install_running());

    let result = match &plan.command {
        Some(command) => install_packages(&plan, command, &staging, &events, &mut cancel).await,
        None => install_program(&plan, &staging, &events, &mut cancel).await,
    };
    let result = match result {
        Ok(()) => {
            let (staging, target) = (staging.clone(), plan.target.clone());
            tokio::task::spawn_blocking(move || replace(&staging, &target)).await?
        }
        error => error,
    };
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&staging);
    }
    result
}

async fn install_program(
    plan: &InstallPlan,
    staging: &Path,
    events: &mpsc::Sender<InstallEvent>,
    cancel: &mut oneshot::Receiver<()>,
) -> Result<()> {
    let id = match plan.program {
        Installable::Provider(profile) => profile.id,
        Installable::Language(id) => id,
    };
    let release = native::release(id).context(t::invalid_plan())?;
    let file = plan.files.first().context(t::invalid_plan())?;
    let http = client::Http::new(false)?;
    let downloads = plan.target.with_extension("download");
    native::fetch_and_unpack(
        &http,
        id,
        &release,
        file,
        (&downloads, staging),
        events,
        cancel,
    )
    .await
}

async fn install_packages(
    plan: &InstallPlan,
    command: &CommandLine,
    staging: &Path,
    events: &mpsc::Sender<InstallEvent>,
    cancel: &mut oneshot::Receiver<()>,
) -> Result<()> {
    let Installable::Provider(profile) = plan.program else {
        bail!(t::invalid_plan());
    };
    let (package, lock) = manifest(profile).context(t::no_pinned_versions())?;
    ensure!(command.cwd.as_deref() == Some(staging), t::invalid_plan());
    let node = find_node().map_err(node_error)?;
    prepare(staging, package, lock)?;
    let _ = events
        .send(InstallEvent::Stage(InstallStage::Packages))
        .await;
    run_npm(command, &node, events, cancel).await?;
    ensure!(
        staging.join("node_modules").join(profile.entry).is_file(),
        t::adapter_file_missing(profile.entry)
    );
    Ok(())
}

/// A clean staging folder with the pinned files.
fn prepare(staging: &Path, package: &str, lock: &str) -> Result<()> {
    if staging.exists() {
        std::fs::remove_dir_all(staging)
            .with_context(|| t::staging_not_removed(staging.display()))?;
    }
    std::fs::create_dir_all(staging).with_context(|| t::folder_not_created(staging.display()))?;
    std::fs::write(staging.join("package.json"), package)?;
    std::fs::write(staging.join("package-lock.json"), lock)?;
    Ok(())
}

/// Puts the staged install in place; an older one is kept until then.
fn replace(staging: &Path, target: &Path) -> Result<()> {
    let old = target.with_extension("old");
    if old.exists() {
        std::fs::remove_dir_all(&old).with_context(|| t::not_removed(old.display()))?;
    }
    if target.exists() {
        rename(target, &old).with_context(|| t::not_replaced(target.display()))?;
    }
    if let Err(error) = rename(staging, target) {
        if old.exists() {
            let _ = std::fs::rename(&old, target);
        }
        return Err(error).with_context(|| t::not_moved(target.display()));
    }
    let _ = std::fs::remove_dir_all(&old);
    Ok(())
}

/// A Windows antivirus may still read programs that were just written, and
/// their folder cannot be renamed until it is done.
fn rename(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut attempts = if cfg!(windows) { 20 } else { 0 };
    loop {
        match std::fs::rename(from, to) {
            Err(error) if attempts > 0 && error.kind() == std::io::ErrorKind::PermissionDenied => {
                attempts -= 1;
                std::thread::sleep(Duration::from_millis(250));
            }
            result => return result,
        }
    }
}

async fn run_npm(
    command: &CommandLine,
    node: &Node,
    events: &mpsc::Sender<InstallEvent>,
    cancel: &mut oneshot::Receiver<()>,
) -> Result<()> {
    let mut npm = CommandWrap::with_new(&command.program, |cmd| {
        if let Some(path) = node.npm_path() {
            cmd.env("PATH", path);
        }
        cmd.args(&command.args)
            .envs(command.env.iter().map(|(k, v)| (k, v)))
            .current_dir(command.cwd.as_deref().unwrap_or(Path::new(".")))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
    });
    hidden(&mut npm);
    let mut child = npm
        .spawn()
        .with_context(|| t::npm_not_started(NODE_MAJOR))?;
    let (lines_tx, mut lines) = mpsc::channel(64);
    forward(
        child.stdout().take().context(t::no_stdout())?,
        lines_tx.clone(),
    );
    forward(child.stderr().take().context(t::no_stderr())?, lines_tx);
    let (mut network, mut full) = (false, false);
    loop {
        tokio::select! {
            _ = &mut *cancel => {
                let _ = child.start_kill();
                let _ = child.wait().await;
                bail!(t::install_cancelled());
            }
            line = lines.recv() => match line {
                Some(line) => {
                    network |= is_network_error(&line);
                    full |= line.contains("ENOSPC");
                    let _ = events.send(InstallEvent::Output(line)).await;
                }
                None => break,
            },
        }
    }
    let status = tokio::select! {
        _ = &mut *cancel => {
            let _ = child.start_kill();
            let _ = child.wait().await;
            bail!(t::install_cancelled());
        }
        status = child.wait() => status?,
    };
    if status.success() {
        return Ok(());
    }
    if full {
        return Err(native::no_space());
    }
    if network {
        bail!(t::npm_offline());
    }
    bail!(t::npm_failed(status))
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
    ensure!(!path.contains(['"', '%']), t::temp_path_unsupported());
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
    let status = cmd.status().context(t::terminal_window_failed())?;
    ensure!(status.success(), t::terminal_window_failed());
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
        .context(t::terminal_app_failed())?;
    ensure!(status.success(), t::terminal_app_failed());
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
        ensure!(!part.contains(['"', '\r', '\n']), t::unsafe_for_cmd());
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
            t::invalid_variable()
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

    fn npm_adapter(legacy: bool) -> Adapter {
        Adapter {
            root: "root".into(),
            legacy,
            program: None,
        }
    }

    fn node() -> Node {
        Node {
            program: "node".into(),
            version: "v24.0.0".into(),
            path: None,
        }
    }

    #[test]
    fn node_is_looked_for_only_when_it_is_needed() {
        let never = || panic!("no Node.js is needed");
        let own = Adapter {
            program: Some("root/kilo".into()),
            ..npm_adapter(false)
        };
        // Installed program, and a provider that will get one.
        let found = choose(Some(own.clone()), true, never);
        assert_eq!((found.adapter, found.node), (Some(own), Ok(None)));
        let found = choose(None, true, never);
        assert_eq!((found.adapter, found.node), (None, Ok(None)));

        // An npm install of an existing user keeps running on their Node.js.
        for legacy in [false, true] {
            let found = choose(Some(npm_adapter(legacy)), true, || Ok(node()));
            assert_eq!(found.adapter, Some(npm_adapter(legacy)));
            assert_eq!(found.node, Ok(Some(node())));
        }
        // Without it the provider's own program is offered instead.
        let found = choose(Some(npm_adapter(false)), true, || Err(NodeCheck::Missing));
        assert_eq!((found.adapter, found.node), (None, Ok(None)));

        // Codex has only npm packages.
        let old = || Err(NodeCheck::TooOld("v20.1.0".into()));
        let found = choose(Some(npm_adapter(false)), false, old);
        assert!(found.adapter.is_some() && found.node.is_err());
        assert!(choose(None, false, old).node.is_err());
    }

    #[test]
    fn the_new_program_replaces_an_npm_install_of_the_same_provider() {
        let agents = tempfile::tempdir().unwrap();
        let profile = Profile {
            id: "kilo",
            entry: "@kilocode/cli/bin/kilo",
            ..test_profile()
        };
        let find = || find_adapter_in(agents.path(), profile);
        assert_eq!(find(), None);
        let touch = |path: PathBuf| {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "x").unwrap();
        };
        touch(agents.path().join("v1/node_modules").join(profile.entry));
        assert!(find().unwrap().legacy);
        let root = agents.path().join("v2/kilo");
        touch(root.join("node_modules").join(profile.entry));
        let npm = find().unwrap();
        assert!(!npm.legacy && npm.program.is_none());
        let start = npm.command(Some(&node()), profile.entry);
        assert_eq!((start.program, start.args.len()), ("node".into(), 1));

        let program = root.join(native::program("kilo").unwrap());
        touch(program.clone());
        let own = find().unwrap();
        assert_eq!(own.entry(profile), program);
        let start = own.command(None, profile.entry);
        assert_eq!((start.program, start.args.len()), (program, 0));
        assert_eq!(own.resources(), None);
        touch(root.join("tree-sitter/tree-sitter.wasm"));
        assert_eq!(own.resources().unwrap().1, root.join("tree-sitter"));
    }

    #[test]
    fn every_npm_package_is_listed_with_its_address_and_checksum() {
        let profile = Profile {
            id: "codex",
            ..test_profile()
        };
        let (package, lock) = manifest(profile).unwrap();
        for (os, cpu, size) in CODEX_SIZES.1 {
            let files = npm_files(lock, os, cpu).unwrap();
            assert_eq!(files.len(), 25);
            assert!(size > 100_000_000);
            let own = format!("-{os}-{cpu}.tgz");
            assert_eq!(files.iter().filter(|f| f.url.ends_with(&own)).count(), 1);
            for file in files {
                assert!(file.url.starts_with("https://registry.npmjs.org/"));
                assert!(file.checksum.starts_with("sha512-"), "{}", file.url);
            }
        }
        // A new version needs new sizes.
        assert!(package.contains(&format!("\"{}\"", CODEX_SIZES.0)));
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
            program: Installable::Provider(Profile {
                id: "kilo",
                ..test_profile()
            }),
            version: "1".into(),
            publisher: "Test",
            page: String::new(),
            files: Vec::new(),
            size: 0,
            command: Some(CommandLine {
                program: node.program,
                args: vec!["-e".into(), script.into()],
                env: Vec::new(),
                cwd: Some(staging(&target)),
            }),
            target: target.clone(),
        };
        let (lines, mut output) = mpsc::channel(16);
        let (cancel, cancelled) = oneshot::channel::<()>();
        let mut cancel = Some(cancel);
        let run = tokio::spawn(carry_out(plan, lines, cancelled));
        let mut next = async || match output.recv().await.unwrap() {
            InstallEvent::Output(line) => line,
            other => format!("{other:?}"),
        };
        assert_eq!(next().await, "Stage(Packages)");
        let first = next().await;
        if let Some(delay) = cancel_after {
            tokio::time::sleep(delay).await;
            cancel.take().unwrap().send(()).unwrap();
        }
        let result = run.await.unwrap();
        drop(cancel);
        let mut seen = vec![first];
        while let Ok(InstallEvent::Output(line)) = output.try_recv() {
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
            "Installation cancelled."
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
        assert!(format!("{:#}", result.unwrap_err()).contains("No connection to the npm registry"));
        assert_eq!(lines, ["npm error code ECONNREFUSED"]);
        assert!(!staging(&target).exists() && !target.exists());

        // npm "succeeds" without the adapter: refused, nothing moved in place.
        let (result, _, target, _dir) = fake_npm("console.log('added 0 packages')", None)
            .await
            .unwrap();
        assert!(format!("{:#}", result.unwrap_err()).contains("but the adapter file"));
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
