//! Texts of `bc-agent`.

messages! {
    request_denied => {
        en: "This operation is unavailable in the current session or folder.",
        pl: "Ta operacja jest niedostępna w bieżącej sesji lub folderze.",
    }
    file_conflict => {
        en: "The file has unsaved edits or needs to be read again before writing.",
        pl: "Plik ma niezapisane zmiany lub wymaga ponownego odczytu przed zapisem.",
    }


    // auth.rs
    unexpected_reply => {
        en: "Unexpected reply from the adapter.",
        pl: "Nieoczekiwana odpowiedź adaptera.",
    }
    use_key_field => {
        en: "Use the “API key” field in the provider's settings.",
        pl: "Użyj pola „Klucz API” w ustawieniach dostawcy.",
    }
    adapter_exited(name, status) => {
        en: "The {name} adapter exited ({status}).",
        pl: "Adapter {name} zakończył pracę ({status}).",
    }
    acp_lost(name) => {
        en: "Lost the ACP connection to {name}.",
        pl: "Utracono połączenie ACP z {name}.",
    }
    initialize_timeout => {
        en: "The adapter did not answer initialize within 30 s.",
        pl: "Adapter nie odpowiedział na initialize w ciągu 30 s.",
    }
    session_timeout => {
        en: "The agent did not open a session within 45 s.",
        pl: "Agent nie otworzył sesji w ciągu 45 s.",
    }
    sign_in_timeout => {
        en: "Signing in did not finish within 10 minutes.",
        pl: "Logowanie nie zakończyło się w ciągu 10 minut.",
    }
    sign_out_timeout => {
        en: "The adapter did not confirm the sign-out within 30 s.",
        pl: "Adapter nie potwierdził wylogowania w ciągu 30 s.",
    }

    // lib.rs
    tool_use => { en: "Tool use", pl: "Użycie narzędzia" }
    process_exited(name, status) => {
        en: "The {name} process exited ({status}).",
        pl: "Proces {name} zakończył pracę ({status}).",
    }
    check_sign_in => {
        en: " Check the sign-in and the access to the model in the agent's CLI.",
        pl: " Sprawdź logowanie i dostęp do modelu w CLI agenta.",
    }
    acp_error(code, message, hint) => {
        en: "ACP error ({code}): {message}.{hint}",
        pl: "Błąd ACP ({code}): {message}.{hint}",
    }
    model_unavailable => {
        en: "The chosen model is not available in this ACP session.",
        pl: "Wybrany model nie jest dostępny w tej sesji ACP.",
    }
    mode_not_set => {
        en: "Could not turn on the chosen agent mode.",
        pl: "Nie udało się włączyć wybranego trybu agenta.",
    }
    model_not_set => { en: "Could not choose the model.", pl: "Nie udało się wybrać modelu." }
    effort_not_set => {
        en: "Could not set the reasoning effort.",
        pl: "Nie udało się ustawić poziomu rozumowania.",
    }
    connection_lost => {
        en: "Lost connection to the agent.",
        pl: "Utracono połączenie z agentem.",
    }
    acp_timeout => {
        en: "ACP initialization timed out.",
        pl: "Przekroczono czas inicjalizacji ACP.",
    }
    acp_version => { en: "Unsupported ACP version.", pl: "Nieobsługiwana wersja ACP." }
    session_closed => { en: "The session is not open.", pl: "Sesja nie jest otwarta." }
    agent_idle => {
        en: "No activity from the agent for 120 s. The connection was closed and the message was not sent again.",
        pl: "Brak aktywności agenta przez 120 s. Zamknięto połączenie bez ponawiania wiadomości.",
    }
    stop_unconfirmed => {
        en: "The agent did not confirm the stop. The connection was closed.",
        pl: "Agent nie potwierdził zatrzymania. Zamknięto połączenie.",
    }

    // options.rs
    not_offered => {
        en: "The agent does not offer this option in this session.",
        pl: "Agent nie oferuje tej opcji w tej sesji.",
    }
    setting_timeout => {
        en: "The agent did not answer the change of the setting.",
        pl: "Agent nie odpowiedział na zmianę ustawienia.",
    }
    setting_unconfirmed => {
        en: "The agent did not confirm the change of the setting.",
        pl: "Agent nie potwierdził zmiany ustawienia.",
    }
    mode_timeout => {
        en: "The agent did not answer the change of mode.",
        pl: "Agent nie odpowiedział na zmianę trybu.",
    }
    no_such_setting => {
        en: "The agent does not have this setting.",
        pl: "Agent nie udostępnia tego ustawienia.",
    }

    // transcript.rs
    cut => { en: "… (shortened)", pl: "… (skrócono)" }
    no_file_link(path) => {
        en: "Could not make a link to the file {path}.",
        pl: "Nie można utworzyć odnośnika do pliku {path}.",
    }
}
