use super::*;
use crate::updates::launch::{supervise, ui_command};
use std::{ffi::OsString, process::Command};

#[test]
fn launcher_handles_fast_hooks_and_forwards_other_arguments_to_its_sibling() {
    let exe = Path::new("Better Code/current/better-code.exe");
    for flag in [
        "--veloapp-install",
        "--VELOAPP-UPDATED",
        "--veloapp-obsolete",
        "--veloapp-uninstall",
    ] {
        assert!(
            ui_command(exe, &[flag.into(), "0.4.0".into()])
                .unwrap()
                .is_none()
        );
    }
    let args: Vec<OsString> = ["--project", "Łódź & 漢字", "", "--veloapp-updated"]
        .map(Into::into)
        .into();
    let ui = ui_command(exe, &args).unwrap().unwrap();
    assert_eq!(ui.get_program(), exe.with_file_name("better-code-ui.exe"));
    assert!(ui.get_args().eq(&args));
    assert!(ui_command(Path::new("BETTER-CODE-UI.exe"), &[]).is_err());
}

fn starts(data: &Path) -> u64 {
    let bytes = fs::read(data.join("recovery/attempt.json")).unwrap();
    serde_json::from_slice::<Value>(&bytes).unwrap()["starts"]
        .as_u64()
        .unwrap()
}

fn lock(data: &Path) -> anyhow::Result<fs::File> {
    let guard = fs::File::create(data.join("state.lock"))?;
    guard.try_lock()?;
    Ok(guard)
}

#[tokio::test]
async fn launcher_counts_spawn_and_loader_failures_then_restores_offline_once() {
    let fixture = Fixture::new().await;
    let mut expected = staged_recovery(&fixture).await;
    let data = fixture.dir.path().join("data");
    let run = |cmd: &mut Command| {
        supervise(cmd, Some(&data), "0.4.0", lock, |data, _| {
            assert!(lock(data).is_err());
            recovery::begin(data, &expected, |checked| {
                assert_eq!(checked.verified.version(), &Version::new(0, 3, 0));
                assert_eq!(fs::read(&checked.package)?, package_bytes());
                assert_eq!(fs::read(data.join("state.db"))?, b"last completed turn");
                Ok(())
            })
        })
    };
    let mut missing = Command::new(data.join("missing.exe"));
    assert!(run(&mut missing).is_err());
    assert_eq!(starts(&data), 1);
    // libtest exits unsuccessfully before running tests, like a PE loader
    // rejecting a missing import after a successful CreateProcess.
    let mut broken = Command::new(std::env::current_exe().unwrap());
    broken
        .arg("--invalid-loader-test")
        .stderr(std::process::Stdio::null());
    assert!(run(&mut broken).is_err());
    assert_eq!(starts(&data), 2);
    run(&mut missing).unwrap();
    assert!(recovery::blocked(&expected.directory, &expected.installed).unwrap());
    expected.installed = Version::new(0, 3, 0);
    // Restored N consumes the warning itself, even with starts == 2.
    assert!(supervise(&mut missing, Some(&data), "0.3.0", lock, |_, _| panic!()).is_err());
    assert!(matches!(
        recovery::begin(&data, &expected, |_| panic!()).unwrap(),
        StartupAction::Continue {
            warning: Some(_),
            ..
        }
    ));
    assert!(!data.join("recovery/attempt.json").exists());
}

#[tokio::test]
async fn launcher_never_counts_a_busy_or_already_recorded_attempt() {
    let fixture = Fixture::new().await;
    let expected = staged_recovery(&fixture).await;
    let data = fixture.dir.path().join("data");
    let mut missing = Command::new(data.join("missing.exe"));
    let busy = lock(&data).unwrap();
    assert!(supervise(&mut missing, Some(&data), "0.4.0", lock, |_, _| panic!()).is_err());
    assert_eq!(starts(&data), 0);
    drop(busy);
    // Simulate the UI's own marker write just before we acquire the lock.
    let raced = |data: &Path| {
        let guard = lock(data)?;
        drop(trial(data, &expected));
        Ok(guard)
    };
    assert!(supervise(&mut missing, Some(&data), "0.4.0", raced, |_, _| panic!()).is_err());
    assert_eq!(starts(&data), 1);
}

#[tokio::test]
async fn launcher_refuses_rollback_after_history_changes() {
    let fixture = Fixture::new().await;
    let expected = staged_recovery(&fixture).await;
    let data = fixture.dir.path().join("data");
    drop(trial(&data, &expected));
    drop(trial(&data, &expected));
    fs::write(data.join("state.db"), b"newer history").unwrap();
    let mut missing = Command::new(data.join("missing.exe"));
    assert!(
        supervise(&mut missing, Some(&data), "0.4.0", lock, |data, _| {
            recovery::begin(data, &expected, |_| panic!())
        })
        .is_err()
    );
    assert_eq!(fs::read(data.join("state.db")).unwrap(), b"newer history");
    assert_eq!(
        fs::read(data.join("recovery/snapshot.db")).unwrap(),
        b"last completed turn"
    );
    assert!(!recovery::blocked(&expected.directory, &expected.installed).unwrap());
}
