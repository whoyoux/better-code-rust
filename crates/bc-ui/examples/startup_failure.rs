//! Shows the message after a failed trial start, without an update.
fn main() {
    bc_ui::show_failure(bc_ui::StartupFailure {
        message: "Version 1.4.1 failed to start again. The next start of Better Code will restore the previous version.".into(),
        detail: "Is a directory (os error 21)".into(),
    })
}
