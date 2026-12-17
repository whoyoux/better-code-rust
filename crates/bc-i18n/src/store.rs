//! Texts of `bc-store`.

messages! {

    // lib.rs
    already_running(path) => {
        en: "Better Code is already running and uses the folder {path}.",
        pl: "Better Code już działa i używa katalogu {path}.",
    }
    folder_not_created(path) => {
        en: "Could not create the folder {path}.",
        pl: "Nie można utworzyć katalogu {path}.",
    }
    operations_failed => {
        en: "Some operations on the database failed.",
        pl: "Nie wszystkie operacje na bazie zakończyły się poprawnie.",
    }
    no_trial_database => { en: "The trial database is missing.", pl: "Brak próbnej bazy." }
    trial_over => { en: "The trial has already ended.", pl: "Próba już zakończona." }
    wal_not_emptied => {
        en: "Could not empty the WAL journal.",
        pl: "Nie udało się opróżnić dziennika WAL.",
    }
    database_in_use => { en: "The database is still in use.", pl: "Baza jest nadal używana." }
    writer_interrupted => {
        en: "The thread that saves the state was interrupted.",
        pl: "Wątek zapisu stanu został przerwany.",
    }
    writer_closed => { en: "Saving the state has ended.", pl: "Zapis stanu został zamknięty." }
    write_interrupted => {
        en: "Saving the state was interrupted.",
        pl: "Zapis stanu został przerwany.",
    }
    wal_refused(mode) => {
        en: "SQLite refused the WAL mode ({mode}).",
        pl: "SQLite odmówił trybu WAL ({mode}).",
    }
    newer_schema(version, supported) => {
        en: "The state database comes from a newer version of Better Code (schema {version}, supported {supported}). Update the application; your data was not changed.",
        pl: "Baza stanu pochodzi z nowszej wersji Better Code (schemat {version}, obsługiwany {supported}). Zaktualizuj aplikację; dane nie zostały zmienione.",
    }
    backup_failed(version, schema) => {
        en: "Could not back up the database before the migration ({version} → {schema}).",
        pl: "Nie udało się zrobić kopii bazy przed migracją ({version} → {schema}).",
    }
    unknown_turn => { en: "Unknown turn.", pl: "Nieznana tura." }
    unknown_subagent => { en: "Unknown subagent.", pl: "Nieznany subagent." }
    final_state_required => {
        en: "The final state of a turn is required.",
        pl: "Stan końcowy tury jest wymagany.",
    }
    unknown_turn_state(status) => {
        en: "Unknown state of a turn: {status}",
        pl: "Nieznany stan tury: {status}",
    }
}
