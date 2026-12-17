use super::*;
use bc_engine::terminal::pasted;
use std::time::{Duration, Instant};

const SIZE: Size = Size {
    columns: 40,
    rows: 10,
    cell: (8, 16),
};

fn text(screen: &Screen) -> String {
    let row = |runs: &Vec<Run>| {
        let mut line = String::new();
        let mut column = 0;
        for run in runs {
            line.extend((column..run.column).map(|_| ' '));
            line.push_str(&run.text);
            column = run.column + run.columns;
        }
        line.trim_end().to_owned()
    };
    screen.rows.iter().map(row).collect::<Vec<_>>().join("\n")
}

fn wait(what: &str, ready: impl Fn() -> bool) {
    let begun = Instant::now();
    while !ready() {
        assert!(begun.elapsed() < Duration::from_secs(20), "no {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn feed(size: Size, bytes: &str) -> Term<Listener> {
    let listener = Listener(Arc::new(Shared {
        status: watch::Sender::new(Status::default()),
        input: OnceLock::new(),
        size: Mutex::new(size),
        colors: Mutex::default(),
    }));
    let mut grid = Term::new(config(size.columns), &Area(size), listener);
    let mut parser: alacritty_terminal::vte::ansi::Processor = Default::default();
    parser.advance(&mut grid, bytes.as_bytes());
    grid
}

#[test]
fn rows_are_split_by_look_and_width() {
    let grid = feed(SIZE, "a \x1b[1;31mb\x1b[0m 漢e\u{301}x\x1b[7m \x1b[0m");
    let shown = screen(&grid);
    let runs: Vec<_> = shown.rows[0]
        .iter()
        .map(|run| (run.column, run.columns, run.text.as_str()))
        .collect();
    // The marked letter and the wide one stand alone.
    let expected = [
        (0, 2, "a "),
        (2, 1, "b"),
        (4, 2, "漢"),
        (6, 1, "e\u{301}"),
        (7, 1, "x"),
        (8, 1, " "),
    ];
    assert_eq!(runs, expected);
    assert_eq!(shown.rows[0][1].style.foreground, Color::Ansi(1));
    assert_eq!(shown.rows[0][5].style.background, Color::Foreground);
    assert_eq!(shown.cursor.map(|c| c.column), Some(9));
    assert_eq!(indexed(16), Color::Rgb(0, 0, 0));
    assert_eq!(indexed(231), Color::Rgb(255, 255, 255));
    assert_eq!(indexed(255), Color::Rgb(238, 238, 238));
}

#[test]
fn history_has_both_limits() {
    let lines = "x\r\n".repeat(6000);
    assert_eq!(screen(&feed(SIZE, &lines)).history, HISTORY);
    let wide = Size {
        columns: 400,
        ..SIZE
    };
    let kept = screen(&feed(wide, &lines)).history;
    assert!(kept < HISTORY && (kept + 1) * 400 * CELL > HISTORY_BYTES);
}

#[cfg(unix)]
#[test]
fn a_shell_talks_changes_size_and_leaves_nothing() {
    let folder = tempfile::tempdir().unwrap();
    let shell = Shell::new("/bin/sh".into(), Vec::new());
    let terminal = start(shell, folder.path().into(), SIZE).unwrap();
    let says = |what: &str| text(&terminal.screen()).contains(what);
    terminal.write(pasted(
        "printf 'za%s\\n' żółć 漢; read a; echo [$a]\n",
        false,
    ));
    wait("unicode", || says("zażółć\nza漢"));
    assert!(!terminal.busy());
    terminal.write(pasted("ąę\n", false));
    wait("answer", || says("[ąę]"));
    terminal.resize(Size {
        columns: 61,
        rows: 12,
        ..SIZE
    });
    terminal.write(pasted("clear; stty size\n", false));
    wait("size", || says("12 61"));
    terminal.select(Select::All);
    assert!(terminal.selected().unwrap().contains("12 61"));
    // One does not listen to the terminal being closed, one has left it.
    let script = "nohup sleep 987 >/dev/null 2>&1 & (trap '' HUP; sleep 986) & echo on$((40+2))\n";
    terminal.write(pasted(script, false));
    wait("jobs", || says("on42"));
    // Neither of them has the terminal.
    assert!(!terminal.busy());
    terminal.write(pasted("sleep 985\n", false));
    wait("program", || terminal.busy());
    let started = processes::of(terminal.0.shell);
    assert!(started.len() >= 5, "{started:?}");
    drop(terminal);
    wait("end", || started.iter().all(|one| !processes::runs(one)));
}

#[cfg(unix)]
#[test]
fn an_ended_shell_tells_its_code_and_takes_a_new_size() {
    let folder = tempfile::tempdir().unwrap();
    let shell = Shell::new(
        "/bin/sh".into(),
        vec!["-c".into(), "echo bye; exit 3".into()],
    );
    let terminal = start(shell, folder.path().into(), SIZE).unwrap();
    let status = terminal.status();
    for columns in 20..60 {
        terminal.resize(Size { columns, ..SIZE });
    }
    wait("end", || status.borrow().ended.is_some());
    assert_eq!(status.borrow().ended, Some(Ended { code: Some(3) }));
    assert!(text(&terminal.screen()).contains("bye"));
}

/// Started by the test below in a terminal.
#[cfg(windows)]
#[test]
#[ignore = "only waits"]
fn sleeper() {
    std::thread::sleep(Duration::from_secs(60));
}

#[cfg(windows)]
#[test]
fn a_console_talks_and_ends_its_programs() {
    const NAME: &str = "bc-terminal-sleeper.exe";
    let folder = tempfile::tempdir().unwrap();
    std::fs::copy(std::env::current_exe().unwrap(), folder.path().join(NAME)).unwrap();
    let shell = Shell::new("cmd.exe".into(), Vec::new());
    let terminal = start(shell.clone(), folder.path().into(), SIZE).unwrap();
    let says = |what: &str| text(&terminal.screen()).contains(what);
    terminal.write(pasted("echo on%OS%ą\n", false));
    wait("answer", || says("onWindows_NTą"));
    assert!(!terminal.busy());
    terminal.resize(Size {
        columns: 70,
        rows: 12,
        ..SIZE
    });
    let run = format!("{NAME} --ignored --exact terminal::tests::sleeper\n");
    terminal.write(pasted(&run, false));
    let runs = || {
        let filter = format!("IMAGENAME eq {NAME}");
        let listed = std::process::Command::new("tasklist")
            .args(["/FI", &filter])
            .output()
            .unwrap();
        String::from_utf8_lossy(&listed.stdout).contains("bc-terminal")
    };
    wait("program", runs);
    assert!(terminal.busy());
    drop(terminal);
    wait("end", || !runs());

    let terminal = start(shell, folder.path().into(), SIZE).unwrap();
    let status = terminal.status();
    terminal.write(pasted("exit 3\n", false));
    wait("code", || status.borrow().ended.is_some());
    assert_eq!(status.borrow().ended, Some(Ended { code: Some(3) }));
}
