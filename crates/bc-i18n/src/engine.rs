//! Texts of `bc-engine`.

messages! {

    // lib.rs
    no_file_panel => {
        en: "This build has no file panel.",
        pl: "Ta kompilacja nie ma panelu plików.",
    }
    no_git => {
        en: "This build has no Git support.",
        pl: "Ta kompilacja nie obsługuje Gita.",
    }
    folder_not_trusted => {
        en: "You have not marked this folder as trusted, so no program runs in it.",
        pl: "Ten folder nie jest oznaczony jako zaufany, więc nie działa w nim żaden program.",
    }
    no_terminal => {
        en: "This build has no terminal.",
        pl: "Ta kompilacja nie ma terminala.",
    }
    no_code_hints => {
        en: "This build has no code hints.",
        pl: "Ta kompilacja nie ma podpowiedzi w kodzie.",
    }
    no_provider_settings => {
        en: "This build does not support provider settings.",
        pl: "Ta kompilacja nie obsługuje ustawień dostawców.",
    }
    empty_message => { en: "The message is empty.", pl: "Wiadomość jest pusta." }
    provider_settings_unread(error) => {
        en: "Could not read the provider settings: {error:#}",
        pl: "Nie udało się odczytać ustawień dostawców: {error:#}",
    }
    between_turns => {
        en: "Session settings can be changed only between the turns of a connected session.",
        pl: "Ustawienia sesji można zmienić tylko między turami połączonej sesji.",
    }
    agent_unavailable => { en: "The agent is unavailable.", pl: "Agent jest niedostępny." }
    cannot_send => {
        en: "A message cannot be sent in this session.",
        pl: "Nie można wysłać wiadomości w tej sesji.",
    }

    // providers.rs
    provider_disabled => {
        en: "This provider is turned off. Turn it on in Settings → Providers to start a new chat.",
        pl: "Ten dostawca jest wyłączony. Włącz go w Ustawieniach → Dostawcy, aby rozpocząć nową rozmowę.",
    }
    status_code(code) => {
        en: "The sign-in status command returned code {code}.",
        pl: "Polecenie stanu logowania zwróciło kod {code}.",
    }
    status_interrupted => {
        en: "The sign-in status command was interrupted.",
        pl: "Polecenie stanu logowania zostało przerwane.",
    }
    sign_in_unchecked => {
        en: "The sign-in could not be checked. Use “Check again”.",
        pl: "Nie udało się sprawdzić logowania. Użyj „Sprawdź ponownie”.",
    }

    // pump.rs
    chat_not_saved(error) => {
        en: "Could not save the chat: {error:#}. The agent was stopped.",
        pl: "Nie udało się zapisać rozmowy: {error:#}. Agent zatrzymany.",
    }
    subagents_not_saved(error) => {
        en: "The last work of the subagents was not saved: {error:#}.",
        pl: "Nie zapisano ostatniej pracy subagentów: {error:#}.",
    }
    not_connected_yet => {
        en: "The agent is not connected yet.",
        pl: "Agent jeszcze się nie połączył.",
    }
    connection_lost => {
        en: "Lost connection to the agent.",
        pl: "Utracono połączenie z agentem.",
    }

    // queue.rs
    answer_stopped => { en: "The answer was stopped.", pl: "Zatrzymano odpowiedź." }
    answer_failed => {
        en: "The agent stopped its answer or reached a limit.",
        pl: "Agent przerwał odpowiedź lub osiągnął limit.",
    }
    attachment_not_sent => {
        en: "An attachment cannot be sent.",
        pl: "Nie można wysłać załącznika.",
    }
    app_restarted => {
        en: "The application was restarted.",
        pl: "Aplikacja została uruchomiona ponownie.",
    }
    provider_off => { en: "The provider is turned off.", pl: "Dostawca jest wyłączony." }
    was_archived => { en: "The chat was in the archive.", pl: "Rozmowa była w archiwum." }

    // attachments.rs, pump.rs
    no_attachments => {
        en: "This build does not support attachments.",
        pl: "Ta kompilacja nie obsługuje załączników.",
    }
    too_many_attachments(max) => {
        en: "A message can have up to {max} attachments.",
        pl: "Wiadomość może mieć najwyżej {max} załączników.",
    }
    images_too_large(max) => {
        en: "The images of one message can have up to {max} MB together.",
        pl: "Obrazy w jednej wiadomości mogą mieć razem najwyżej {max} MB.",
    }
    images_unsupported(name) => {
        en: "{name} was not sent: this agent does not accept images.",
        pl: "Nie wysłano {name}: ten agent nie przyjmuje obrazów.",
    }

    // secrets.rs
    key_store_unavailable => {
        en: "The system credential store is not accessible.",
        pl: "Nie można uzyskać dostępu do systemowego magazynu kluczy.",
    }
    unknown_key_provider => {
        en: "Unknown provider of the API key.",
        pl: "Nieznany dostawca klucza API.",
    }
    invalid_key => { en: "Invalid API key.", pl: "Nieprawidłowy klucz API." }

    // store.rs
    unknown_turn => { en: "Unknown turn.", pl: "Nieznana tura." }
    unknown_subagent => { en: "Unknown subagent.", pl: "Nieznany subagent." }

    // updates.rs
    development_build => {
        en: "A development build does not download updates.",
        pl: "Wersja deweloperska nie pobiera aktualizacji.",
    }
    no_trusted_key => {
        en: "Updates are off: no signing key is pinned.",
        pl: "Aktualizacje są wyłączone: brak przypiętego klucza podpisu.",
    }
    no_packages => {
        en: "There are no update packages for this system.",
        pl: "Brak paczek aktualizacji dla tego systemu.",
    }
    no_data_folder => {
        en: "There is no data folder for downloaded updates.",
        pl: "Brak katalogu danych na pobrane aktualizacje.",
    }
    check_failed(detail) => {
        en: "Could not check for updates: {detail}",
        pl: "Nie udało się sprawdzić aktualizacji: {detail}",
    }
    rate_limited => {
        en: "GitHub is temporarily limiting requests. Better Code will try later.",
        pl: "GitHub tymczasowo ogranicza zapytania. Spróbujemy później.",
    }
    update_rejected(detail) => {
        en: "Update rejected: {detail}",
        pl: "Aktualizacja odrzucona: {detail}",
    }
    update_not_stored(detail) => {
        en: "The update could not be saved: {detail}",
        pl: "Nie można zapisać aktualizacji: {detail}",
    }
    agent_answering => {
        en: "The agent is still working on an answer.",
        pl: "Agent wciąż pracuje nad odpowiedzią.",
    }
    agent_asks => {
        en: "The agent is waiting for your permission.",
        pl: "Agent czeka na Twoją zgodę.",
    }
    queue_waiting => {
        en: "The queue still has messages to send.",
        pl: "Kolejka ma jeszcze wiadomości do wysłania.",
    }
    agents_answering(chats) => plural {
        en: ["The agent is still working in {chats} chat.", "Agents are still working in {chats} chats."],
        pl: ["Agent wciąż pracuje w {chats} rozmowie.", "Agenci wciąż pracują w {chats} rozmowach.", "Agenci wciąż pracują w {chats} rozmowach."],
    }
    agents_ask(requests) => plural {
        en: ["{requests} request waits for your permission.", "{requests} requests wait for your permission."],
        pl: ["{requests} prośba o zgodę czeka na decyzję.", "{requests} prośby o zgodę czekają na decyzję.", "{requests} próśb o zgodę czeka na decyzję."],
    }
    queues_waiting(chats) => plural {
        en: ["The queue of {chats} chat has messages to send.", "The queues of {chats} chats have messages to send."],
        pl: ["Kolejka w {chats} rozmowie ma wiadomości do wysłania.", "Kolejki w {chats} rozmowach mają wiadomości do wysłania.", "Kolejki w {chats} rozmowach mają wiadomości do wysłania."],
    }
}
