//! Windows Velopack entry point. The UI can fail in the PE loader, before
//! Rust gets a chance to enter main. Only watch an outstanding upgrade.
use super::{StartupAction, installer};
use anyhow::{Result, bail, ensure};
use std::{ffi::OsString, path::Path, process::Command, time::Duration};

#[cfg(windows)]
pub fn start_windows_ui<G>(version: &str, lock: impl Fn(&Path) -> Result<G>) -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let Some(mut ui) = ui_command(&std::env::current_exe()?, &args)? else {
        super::run_installer_hooks();
        return Ok(());
    };
    let data = crate::data_dir().ok().filter(|data| {
        data.join("recovery/attempt.json").is_file()
            && super::is_packaged_build()
            && super::installation() == super::VELOPACK_INSTALLATION
    });
    supervise(
        &mut ui,
        data.as_deref(),
        version,
        lock,
        super::begin_startup,
    )
}

pub(super) fn ui_command(exe: &Path, args: &[OsString]) -> Result<Option<Command>> {
    // Match Velopack 1.2.161 fast callbacks, including during downgrade.
    // The UI handles normal starts and inherits first-run/restart variables.
    if args.len() >= 2
        && [
            "--veloapp-install",
            "--veloapp-updated",
            "--veloapp-obsolete",
            "--veloapp-uninstall",
        ]
        .iter()
        .any(|flag| args[0].eq_ignore_ascii_case(flag))
    {
        return Ok(None);
    }
    const UI: &str = "better-code-ui.exe";
    ensure!(
        !exe.file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case(UI)),
        "Nieprawidłowa nazwa programu startowego."
    );
    let mut command = Command::new(exe.with_file_name(UI));
    command.args(args);
    Ok(Some(command))
}

fn snapshot(data: &Path) -> Option<Vec<u8>> {
    installer::read_file(&data.join("recovery/attempt.json"), 4096).ok()
}

pub(super) fn supervise<G>(
    ui: &mut Command,
    data: Option<&Path>,
    version: &str,
    lock: impl Fn(&Path) -> Result<G>,
    begin: impl Fn(&Path, &str) -> Result<StartupAction>,
) -> Result<()> {
    // Only the UI can report repair errors, clean up a completed rollback
    // or finish a promotion. Never start the UI while holding state.lock.
    let pending = data.and_then(|data| {
        let bytes = snapshot(data)?;
        let state: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
        (state["to"].as_str()? == version).then_some((data, bytes, state["starts"].as_u64()?))
    });
    let Some((data, bytes, starts)) = pending else {
        ui.spawn()?;
        return Ok(());
    };
    let unchanged = || snapshot(data).as_ref() == Some(&bytes);
    if starts >= 2 {
        // Use the same signed, offline rollback as the UI. Update.exe waits
        // for its direct parent (this process), so return immediately.
        if let Ok(_guard) = lock(data)
            && unchanged()
            && matches!(begin(data, version), Ok(StartupAction::Restarting))
        {
            return Ok(());
        }
        ui.spawn()?;
        return Ok(());
    }
    let failure = match ui.spawn() {
        Err(error) => anyhow::Error::from(error),
        Ok(mut child) => loop {
            if let Some(status) = child.try_wait()? {
                if status.success() {
                    return Ok(());
                }
                break anyhow::anyhow!("Aplikacja zakończyła się błędem ({status}).");
            }
            // No timeout: a slow startup is not a failed startup. Once the
            // UI records its own attempt, leave it free to update on exit.
            if !unchanged() {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(50));
        },
    };
    // A concurrent instance or an ordinary crash after main may already
    // have advanced this exact attempt. Never charge the same start twice.
    if let Ok(_guard) = lock(data)
        && unchanged()
    {
        begin(data, version)?;
    }
    bail!(failure)
}
