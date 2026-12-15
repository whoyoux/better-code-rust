//! Shows the message after a failed trial start, without an update.
fn main() {
    bc_ui::show_failure(bc_ui::StartupFailure {
        message: "Wersja 1.4.1 znowu się nie uruchomiła. Następne uruchomienie Better Code przywróci poprzednią wersję.".into(),
        detail: "Is a directory (os error 21)".into(),
    })
}
