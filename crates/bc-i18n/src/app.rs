//! Texts of `bc-app`.

messages! {

    // main.rs
    update_needs_repair => {
        en: "The update needs repair. Your data stays on the disk.",
        pl: "Aktualizacja wymaga naprawy. Dane pozostają na dysku.",
    }
    chats_not_saved(error) => {
        en: "Chats in this window will not be saved. {error:#}",
        pl: "Rozmowy z tego okna nie zostaną zapisane. {error:#}",
    }
    update_not_installed => {
        en: "The update could not be installed when the application last quit. Check for updates again in the settings.",
        pl: "Nie udało się zainstalować aktualizacji przy ostatnim wyjściu. Sprawdź aktualizacje ponownie w ustawieniach.",
    }
    read_chats => { en: "the chats", pl: "rozmów" }
    read_last_model => { en: "the last model", pl: "ostatniego modelu" }
    read_providers => { en: "the provider settings", pl: "ustawień dostawców" }
    read_names => { en: "the names of settings", pl: "nazw ustawień" }
    read_color_mode => { en: "the color mode", pl: "trybu kolorów" }
    read_files_width => { en: "the width of the file panel", pl: "szerokości panelu plików" }
    read_trusted => { en: "the trusted folders", pl: "zaufanych folderów" }
    read_drafts => { en: "text that was not sent or saved", pl: "niewysłanego i niezapisanego tekstu" }
    update_unconfirmed => {
        en: "The update could not be confirmed.",
        pl: "Nie udało się potwierdzić aktualizacji.",
    }
    close_first => { en: " Close this window first.", pl: " Najpierw zamknij to okno." }
    update_not_handed(error) => {
        en: "The update could not be handed over: {error:#}",
        pl: "Nie udało się przekazać aktualizacji: {error:#}",
    }
    not_read(label, error) => {
        en: "Could not read {label}: {error:#}",
        pl: "Nie udało się odczytać {label}: {error:#}",
    }

    // providers.rs
    reinstall_for_key => {
        en: "Reinstall the adapter to use the saved API key.",
        pl: "Zainstaluj ponownie adapter, aby użyć zapisanego klucza API.",
    }
    save_key_first => {
        en: "Save an API key in the provider's settings first.",
        pl: "Najpierw zapisz klucz API w ustawieniach dostawcy.",
    }
    key_session_failed => {
        en: "Could not open a session with the API key.",
        pl: "Nie udało się otworzyć sesji z kluczem API.",
    }
    use_key_field => {
        en: "Use the “API key” field in the provider's settings.",
        pl: "Użyj pola „Klucz API” w ustawieniach dostawcy.",
    }
    no_sign_out => {
        en: "This provider does not offer signing out here. Sign out with its own tool.",
        pl: "Ten dostawca nie udostępnia wylogowania. Wyloguj się jego własnym narzędziem.",
    }
    adapter_not_installed => {
        en: "The adapter is not installed.",
        pl: "Adapter nie jest zainstalowany.",
    }

    // themes.rs
    file_not_text => { en: "The file is not UTF-8 text.", pl: "Plik nie jest tekstem UTF-8." }
    theme_is_not_a_file(name) => { en: "{name} is not a file.", pl: "{name} nie jest plikiem." }
    theme_too_large(name) => {
        en: "{name} is larger than 1 MB, so it is not a color theme.",
        pl: "{name} ma ponad 1 MB, więc nie jest motywem kolorów.",
    }
    include_loop(name) => {
        en: "{name}: the theme includes too many files or itself.",
        pl: "{name}: motyw dołącza zbyt wiele plików albo sam siebie.",
    }
    include_missing(name, include) => {
        en: "{name} needs the file {include}, which is not there. Choose the theme in the folder of its extension.",
        pl: "{name} potrzebuje pliku {include}, którego brakuje. Wybierz motyw w folderze jego rozszerzenia.",
    }
    include_outside(name, include) => {
        en: "{name} includes {include} from outside its folder. Such a file is not read.",
        pl: "{name} dołącza {include} spoza swojego folderu. Takiego pliku nie wczytujemy.",
    }
    themes_folder_unreadable => {
        en: "The themes folder cannot be read.",
        pl: "Nie można odczytać folderu themes.",
    }
    file_over_limit => { en: "The file is larger than 256 KiB.", pl: "Plik przekracza 256 KiB." }
    too_many_themes => {
        en: "themes: More than 128 themes.",
        pl: "themes: Przekroczono limit 128 motywów.",
    }
    settings_not_read(error) => {
        en: "The settings could not be read, so the defaults apply. {error:#}",
        pl: "Nie udało się wczytać ustawień, więc działają domyślne. {error:#}",
    }
    object_expected => { en: "The field must contain an object.", pl: "Pole musi zawierać obiekt." }
    text_expected => { en: "The field must contain text.", pl: "Pole musi zawierać tekst." }
    unknown_agent(names) => { en: "Unknown agent. Known ones: {names}.", pl: "Nieznany agent. Znani agenci: {names}." }
    field_not_allowed => { en: "This field cannot be set here.", pl: "Tego pola nie można tu ustawić." }
    only_project_mode(mode) => {
        en: "A project can only choose the mode “{mode}”, in which the agent changes nothing.",
        pl: "Projekt może wybrać tylko tryb „{mode}”, w którym agent niczego nie zmienia.",
    }
    no_project_mode => {
        en: "A project cannot choose the mode of this agent.",
        pl: "Projekt nie może wybrać trybu tego agenta.",
    }
    flag_expected => { en: "Expected true or false.", pl: "Oczekiwano true albo false." }
    one_of_expected(names) => { en: "Expected one of: {names}.", pl: "Oczekiwano jednej z wartości: {names}." }
    version_expected(version) => { en: "Expected {version}.", pl: "Oczekiwano {version}." }
    settings_newer(version) => {
        en: "A newer Better Code uses version {version}. Fields unknown to this one are kept but have no effect.",
        pl: "Wersji {version} używa nowszy Better Code. Pola nieznane tej wersji zostają w pliku, ale nie działają.",
    }
    settings_not_file => {
        en: "settings.json must be a regular file.",
        pl: "Oczekiwano pliku settings.json.",
    }
    settings_not_object => {
        en: "settings.json must contain an object.",
        pl: "settings.json musi zawierać obiekt.",
    }

}
