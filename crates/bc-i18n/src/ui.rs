//! Texts of `bc-ui`.

messages! {
    draft => { en: "Unsent message", pl: "Niewysłana wiadomość" }
    code => { en: "Code", pl: "Kod" }
    code_intro => {
        en: "Types, errors and definitions in the file editor come from language servers: separate programs that read your project on this computer. They send nothing out.",
        pl: "Typy, błędy i definicje w edytorze plików podają serwery języków: osobne programy, które czytają projekt na tym komputerze. Niczego nie wysyłają.",
    }
    code_unavailable => {
        en: "There is no language server for this computer yet.",
        pl: "Nie ma jeszcze serwera języka dla tego komputera.",
    }
    hints_switch => { en: "Hints in the editor", pl: "Podpowiedzi w edytorze" }
    language_not_installed => { en: "Not installed", pl: "Niezainstalowany" }
    language_explained => {
        en: "This program finds types, errors and definitions in the code. It works without Node.js and starts when you open a file it reads. Nothing has been downloaded yet. After you confirm, Better Code downloads the file below from its publisher, checks its checksum and unpacks it to the application's folder.",
        pl: "Ten program znajduje w kodzie typy, błędy i definicje. Działa bez Node.js i uruchamia się po otwarciu pliku, który czyta. Nic jeszcze nie zostało pobrane. Po potwierdzeniu Better Code pobierze poniższy plik od wydawcy, sprawdzi sumę kontrolną i rozpakuje go do folderu aplikacji.",
    }
    license => { en: "Licence:", pl: "Licencja:" }
    hints_missing(name) => {
        en: "Hints for {name} are not installed.",
        pl: "Podpowiedzi dla {name} nie są zainstalowane.",
    }
    hints_failed(reason) => {
        en: "Hints do not work: {reason} Editing is not affected.",
        pl: "Podpowiedzi nie działają: {reason} Nie wpływa to na edycję.",
    }
    hints_see => { en: "See and install", pl: "Zobacz i zainstaluj" }
    hints_turn_off => { en: "Turn off", pl: "Wyłącz" }
    problem_error => { en: "Error", pl: "Błąd" }
    problem_warning => { en: "Warning", pl: "Ostrzeżenie" }
    problem_remark => { en: "Remark", pl: "Uwaga" }
    next_error(count) => plural {
        en: ["{count} error. Go to it", "{count} errors. Go to the next one"],
        pl: ["{count} błąd. Przejdź do niego", "{count} błędy. Przejdź do następnego", "{count} błędów. Przejdź do następnego"],
    }
    next_warning(count) => plural {
        en: ["{count} warning. Go to it", "{count} warnings. Go to the next one"],
        pl: ["{count} ostrzeżenie. Przejdź do niego", "{count} ostrzeżenia. Przejdź do następnego", "{count} ostrzeżeń. Przejdź do następnego"],
    }
    definition_back => { en: "Back to where you came from", pl: "Wróć do poprzedniego miejsca" }
    menu_definition => { en: "Go to Definition", pl: "Przejdź do definicji" }
    menu_hover => { en: "Show Type", pl: "Pokaż typ" }
    menu_usages => { en: "Find Usages", pl: "Znajdź użycia" }
    menu_rename => { en: "Rename…", pl: "Zmień nazwę…" }
    menu_fix => { en: "Quick Fix…", pl: "Szybka poprawka…" }
    in_files(count) => plural {
        en: ["{count} file", "{count} files"],
        pl: ["{count} pliku", "{count} plikach", "{count} plikach"],
    }
    usages_places(count) => plural {
        en: ["{count} usage", "{count} usages"],
        pl: ["{count} użycie", "{count} użycia", "{count} użyć"],
    }
    usages_title(name, places, files) => { en: "{name}: {places} in {files}", pl: "{name}: {places} w {files}" }
    usages_none => { en: "No usages found here.", pl: "Nie znaleziono tu użyć." }
    fixes_none => { en: "There is no quick fix here.", pl: "Nie ma tu szybkiej poprawki." }
    rename_nothing => { en: "There is no name to change here.", pl: "Nie ma tu nazwy, którą można zmienić." }
    rename_label(name) => { en: "New name for {name}:", pl: "Nowa nazwa zamiast {name}:" }
    rename_show => { en: "Show changes", pl: "Pokaż zmiany" }
    rename_not_a_name => { en: "Use letters, digits, _ and $, and do not start with a digit.", pl: "Użyj liter, cyfr, _ i $ i nie zaczynaj od cyfry." }
    rename_refused => { en: "TypeScript did not give any changes. Try again.", pl: "TypeScript nie podał żadnych zmian. Spróbuj ponownie." }
    rename_title(old, new) => { en: "Rename {old} to {new}", pl: "Zmiana nazwy {old} na {new}" }
    change_apply(files) => { en: "Change in {files}", pl: "Zmień w {files}" }
    change_done(files) => { en: "Changed and saved in {files}.", pl: "Zmieniono i zapisano w {files}." }
    change_done_unsaved(files) => { en: "Changed in {files}. The open one had unsaved text and still is not saved.", pl: "Zmieniono w {files}. Otwarty plik miał niezapisany tekst i nadal nie jest zapisany." }
    change_undone(files) => { en: "Undone in {files}.", pl: "Cofnięto w {files}." }
    change_stale(path) => { en: "{path} has changed in the meantime. No file was changed.", pl: "{path} zmienił się w międzyczasie. Nie zmieniono żadnego pliku." }
    change_unreadable(path) => { en: "{path} cannot be read as text. No file was changed.", pl: "Nie można odczytać {path} jako tekstu. Nie zmieniono żadnego pliku." }
    change_outside(path) => { en: "This would change a file outside the project: {path}. No file was changed.", pl: "Ta zmiana obejmuje plik poza projektem: {path}. Nie zmieniono żadnego pliku." }
    change_files => { en: "This would create or move files. Better Code only changes text here.", pl: "Ta zmiana tworzy lub przenosi pliki. Better Code zmienia tu tylko tekst." }
    change_half(path, files) => { en: "{path} could not be changed, and these files still have the new text: {files}", pl: "Nie udało się zmienić {path}, a w tych plikach został już nowy tekst: {files}" }
    read_only => { en: "Read-only", pl: "Tylko do odczytu" }

    image_fit => { en: "Fit", pl: "Dopasuj" }
    image_source => { en: "Source", pl: "Kod" }
    image_show => { en: "Image", pl: "Obraz" }
    image_limit => { en: "Preview limit exceeded (32 MiB, 2 MiB for SVG, 8192 px per side, 24 million pixels across up to 300 frames).", pl: "Przekroczono limit podglądu (32 MiB, 2 MiB dla SVG, 8192 px na bok, 24 mln pikseli łącznie w maks. 300 klatkach)." }
    image_invalid => { en: "The image is damaged or its format is unsupported.", pl: "Obraz jest uszkodzony lub jego format nie jest obsługiwany." }
    pdf_fit => { en: "Fit width", pl: "Do szerokości" }
    pdf_find => { en: "Find in file", pl: "Znajdź w pliku" }
    pdf_locked => { en: "This file needs a password. It is not saved.", pl: "Ten plik wymaga hasła. Nie jest ono zapisywane." }
    pdf_password => { en: "Password", pl: "Hasło" }
    pdf_password_wrong => { en: "Wrong password.", pl: "Nieprawidłowe hasło." }
    pdf_open => { en: "Open", pl: "Otwórz" }
    pdf_invalid => { en: "The PDF file is damaged or uses unsupported encryption.", pl: "Plik PDF jest uszkodzony lub używa nieobsługiwanego szyfrowania." }
    pdf_too_large => { en: "The PDF file is larger than 256 MiB.", pl: "Plik PDF ma ponad 256 MiB." }
    pdf_page_failed => { en: "This page cannot be shown.", pl: "Tej strony nie można pokazać." }

    tree_open => { en: "Open", pl: "Otwórz" }
    tree_external => { en: "Open in Default App", pl: "Otwórz w domyślnym programie" }
    tree_finder => { en: "Show in Finder", pl: "Pokaż w Finderze" }
    tree_explorer => { en: "Show in File Explorer", pl: "Pokaż w Eksploratorze plików" }
    tree_project => { en: "Show Project Folder", pl: "Pokaż folder projektu" }
    tree_path => { en: "Copy Path", pl: "Kopiuj ścieżkę" }
    tree_relative => { en: "Copy Relative Path", pl: "Kopiuj ścieżkę względną" }
    tree_rename => { en: "Rename", pl: "Zmień nazwę" }
    tree_file => { en: "New File", pl: "Nowy plik" }
    tree_folder => { en: "New Folder", pl: "Nowy folder" }
    tree_trash(name) => { en: "Move “{name}” to the Trash?", pl: "Przenieść „{name}” do Kosza?" }
    tree_busy => { en: "Wait for the file to finish saving.", pl: "Poczekaj na zakończenie zapisu." }

    general => { en: "General", pl: "Ogólne" }
    general_intro => {
        en: "Settings of the whole application.",
        pl: "Ustawienia całej aplikacji.",
    }
    language => { en: "Language", pl: "Język" }
    language_hint => {
        en: "Applies at once, without a restart.",
        pl: "Działa od razu, bez ponownego uruchomienia.",
    }
    language_not_saved(error) => {
        en: "The language was not saved: {error}",
        pl: "Nie zapisano języka: {error}",
    }
    logs => { en: "Application logs", pl: "Logi aplikacji" }
    logs_hint => {
        en: "Times, operations and error types for troubleshooting. Messages, API keys and tokens are not written to the logs.",
        pl: "Czasy, operacje i rodzaje błędów do szukania przyczyn problemów. Wiadomości, klucze API i tokeny nie są zapisywane w logach.",
    }
    notifications => { en: "Notifications", pl: "Powiadomienia" }
    notifications_hint => {
        en: "When the window is not active: the agent has finished or is waiting for your permission. Your system may ask you to allow them.",
        pl: "Gdy okno jest nieaktywne: agent skończył albo czeka na Twoją zgodę. System może zapytać o pozwolenie.",
    }
    notification_titles => { en: "Chat title in notifications", pl: "Tytuł rozmowy w powiadomieniach" }
    notification_titles_hint => {
        en: "The title is often the start of your message. Other people may see it on the screen.",
        pl: "Tytułem jest często początek Twojej wiadomości. Inne osoby mogą go zobaczyć na ekranie.",
    }
    notifications_not_saved(error) => {
        en: "The notification settings were not saved: {error}",
        pl: "Nie udało się zapisać ustawień powiadomień: {error}",
    }
    notice_finished(agent) => { en: "{agent} has finished", pl: "{agent}: odpowiedź gotowa" }
    notice_failed(agent) => { en: "{agent} stopped with an error", pl: "{agent}: praca przerwana błędem" }
    notice_waiting(agent) => { en: "{agent} is waiting for your permission", pl: "{agent} czeka na Twoją zgodę" }
    notice_hidden => { en: "Click to open the chat.", pl: "Kliknij, aby otworzyć rozmowę." }
    desktop_shortcut => { en: "Shortcut on the desktop", pl: "Skrót na pulpicie" }
    desktop_shortcut_hint => {
        en: "Starts Better Code from the Windows desktop. It stays after updates and goes away when you uninstall the application.",
        pl: "Uruchamia Better Code z pulpitu Windows. Zostaje po aktualizacjach i znika po odinstalowaniu aplikacji.",
    }
    desktop_shortcut_question => {
        en: "Add a shortcut to the desktop?",
        pl: "Dodać skrót na pulpicie?",
    }
    desktop_shortcut_later => {
        en: "You can change this later in Settings → General.",
        pl: "Możesz to później zmienić w Ustawieniach → Ogólne.",
    }
    desktop_shortcut_add => { en: "Add", pl: "Dodaj" }
    desktop_shortcut_decline => { en: "No, thanks", pl: "Nie, dziękuję" }
    desktop_shortcut_failed(error) => {
        en: "The desktop shortcut was not changed: {error}",
        pl: "Nie udało się zmienić skrótu na pulpicie: {error}",
    }
    desktop_answer_not_saved(error) => {
        en: "The answer was not saved, so the question may come back: {error}",
        pl: "Nie zapisano odpowiedzi, więc pytanie może wrócić: {error}",
    }
    open_log_folder => { en: "Open folder", pl: "Otwórz folder" }
    log_folder_unavailable(error) => {
        en: "The log folder could not be opened: {error}",
        pl: "Nie udało się otworzyć folderu logów: {error}",
    }

    key_placeholder => { en: "Type or paste an API key", pl: "Wpisz lub wklej klucz API" }
    write_message => { en: "Write a message…", pl: "Napisz wiadomość…" }
    search_model => { en: "Search models…", pl: "Szukaj modelu…" }

    // activity.rs
    new_file => { en: "new file", pl: "nowy plik" }
    show_whole(total) => { en: "Show all (lines: {total})", pl: "Pokaż całość (linie: {total})" }
    cancelled => { en: "Cancelled", pl: "Anulowano" }
    subagent_asks(name) => { en: "Subagent {name} asks for permission", pl: "Subagent {name} prosi o zgodę" }
    subagent_question(name) => { en: "Question from subagent {name}", pl: "Pytanie od subagenta {name}" }
    subagent_name(number) => { en: "Subagent {number}", pl: "Subagent {number}" }
    subagents_started(count) => plural {
        en: ["Started {count} subagent", "Started {count} subagents"],
        pl: ["Uruchomiono {count} subagenta", "Uruchomiono {count} subagentów", "Uruchomiono {count} subagentów"],
    }
    subagent_working => { en: "Working", pl: "Pracuje" }
    subagent_done => { en: "Done", pl: "Gotowy" }
    subagent_approval => { en: "Waiting for approval", pl: "Czeka na zgodę" }
    subagent_reply => { en: "Waiting for an answer", pl: "Czeka na odpowiedź" }
    subagent_stopped => { en: "Stopped", pl: "Zatrzymany" }
    subagent_interrupted => { en: "Interrupted", pl: "Przerwany" }
    subagent_unconfirmed => { en: "Unconfirmed", pl: "Stan nieznany" }
    subagent_idle => { en: "Idle", pl: "Bezczynny" }
    subagent_seconds(seconds) => { en: "{seconds} s", pl: "{seconds} s" }
    subagent_duration(minutes, seconds) => { en: "{minutes} min {seconds} s", pl: "{minutes} min {seconds} s" }
    subagent_parent => { en: "Open parent conversation", pl: "Otwórz rozmowę nadrzędną" }
    subagent_to_main => { en: "Open in the main view", pl: "Otwórz w głównym widoku" }
    subagent_from(name) => { en: "From: {name}", pl: "Od: {name}" }
    subagent_to(name) => { en: "To: {name}", pl: "Do: {name}" }
    subagent_main_agent => { en: "main agent", pl: "główny agent" }
    subagent_another => { en: "another agent", pl: "inny agent" }
    subagent_not_shown => { en: "The agent did not share the text of this message.", pl: "Agent nie udostępnił treści tej wiadomości." }
    subagent_nothing_yet => { en: "Nothing here yet.", pl: "Na razie nic tu nie ma." }
    subagent_not_saved => { en: "This conversation was not saved.", pl: "Ta rozmowa nie została zapisana." }
    subagent_apart => { en: "The agent tells this conversation differently.", pl: "Agent podaje inny przebieg tej rozmowy." }
    subagent_saved => { en: "Saved here", pl: "Zapis tutaj" }
    subagent_told => { en: "From the agent", pl: "Według agenta" }
    subagent_answer_in_chat => { en: "Answer in the main conversation.", pl: "Odpowiedz w głównej rozmowie." }
    subagents_panel => { en: "Subagents", pl: "Subagenci" }
    subagents_panel_none => { en: "This conversation has no subagents.", pl: "Ta rozmowa nie ma subagentów." }
    subagents_all => { en: "All subagents", pl: "Wszyscy subagenci" }
    subagents_working(count) => plural {
        en: ["{count} working", "{count} working"],
        pl: ["{count} pracuje", "{count} pracuje", "{count} pracuje"],
    }
    subagents_waiting(count) => plural {
        en: ["{count} waiting", "{count} waiting"],
        pl: ["{count} czeka", "{count} czeka", "{count} czeka"],
    }
    subagents_done(count) => plural {
        en: ["{count} done", "{count} done"],
        pl: ["{count} gotowy", "{count} gotowych", "{count} gotowych"],
    }
    subagents_stopped(count) => plural {
        en: ["{count} stopped", "{count} stopped"],
        pl: ["{count} zatrzymany", "{count} zatrzymanych", "{count} zatrzymanych"],
    }
    subagents_failed(count) => plural {
        en: ["{count} failed", "{count} failed"],
        pl: ["{count} z błędem", "{count} z błędem", "{count} z błędem"],
    }
    subagents_interrupted(count) => plural {
        en: ["{count} interrupted", "{count} interrupted"],
        pl: ["{count} przerwany", "{count} przerwanych", "{count} przerwanych"],
    }
    subagents_idle(count) => plural {
        en: ["{count} idle", "{count} idle"],
        pl: ["{count} bezczynny", "{count} bezczynnych", "{count} bezczynnych"],
    }
    subagents_unknown(count) => plural {
        en: ["{count} unconfirmed", "{count} unconfirmed"],
        pl: ["{count} o nieznanym stanie", "{count} o nieznanym stanie", "{count} o nieznanym stanie"],
    }
    subagent_stop_named(name) => { en: "Stop {name}", pl: "Zatrzymaj {name}" }
    subagent_stopping => { en: "Stopping…", pl: "Zatrzymywanie…" }
    subagent_stop_failed(name, error) => {
        en: "Could not stop {name}: {error}",
        pl: "Nie udało się zatrzymać subagenta {name}: {error}",
    }
    subagent_fold(name) => { en: "Collapse {name}", pl: "Zwiń {name}" }
    subagent_unfold(name) => { en: "Expand {name}", pl: "Rozwiń {name}" }
    side_files => { en: "Files", pl: "Pliki" }
    agent_asks => { en: "The agent asks for permission", pl: "Agent prosi o zgodę" }

    // project.rs
    project_page => { en: "Project", pl: "Projekt" }
    project_intro => {
        en: "What a new chat starts with in this folder. A setting of yours wins over the .better-code.json file of the project, and the file over your last choice.",
        pl: "Z czym zaczyna nowa rozmowa w tym folderze. Twoje ustawienie jest ważniejsze niż plik .better-code.json projektu, a plik niż Twój ostatni wybór.",
    }
    project_none => {
        en: "The open chat has no project. Below are the settings for every project.",
        pl: "Otwarta rozmowa nie ma projektu. Poniżej są ustawienia dla wszystkich projektów.",
    }
    project_no_file => {
        en: "This project has no .better-code.json file.",
        pl: "Ten projekt nie ma pliku .better-code.json.",
    }
    project_ignored => {
        en: "Parts of the project's file are ignored:",
        pl: "Część pliku projektu jest pomijana:",
    }
    project_model => { en: "Model", pl: "Model" }
    project_effort => { en: "Effort", pl: "Wysiłek" }
    project_mode => { en: "Mode", pl: "Tryb" }
    source_agent => { en: "Agent's default", pl: "Domyślne agenta" }
    source_last => { en: "Last choice", pl: "Ostatni wybór" }
    source_project => { en: "Project's file", pl: "Plik projektu" }
    source_user => { en: "Yours, every project", pl: "Twoje, każdy projekt" }
    source_user_project => { en: "Yours, this project", pl: "Twoje, ten projekt" }
    project_reset => { en: "Remove your setting", pl: "Usuń swoje ustawienie" }
    project_keep => {
        en: "Use the open chat's settings in this project",
        pl: "Używaj w tym projekcie ustawień otwartej rozmowy",
    }
    settings_not_saved(error) => {
        en: "The setting was not saved: {error}",
        pl: "Nie zapisano ustawienia: {error}",
    }

    // questions.rs
    agent_question => { en: "The agent has a question", pl: "Agent ma pytanie" }
    send_answer => { en: "Send answer", pl: "Wyślij odpowiedź" }
    skip_question => { en: "Skip", pl: "Pomiń" }
    skipped => { en: "Skipped", pl: "Pominięto" }
    your_answer => { en: "Your answer", pl: "Twoja odpowiedź" }
    own_answer => { en: "Your own answer or a note", pl: "Własna odpowiedź lub uwaga" }
    question_no_secrets => {
        en: "The answer goes to the agent and stays in the chat. Do not enter passwords or keys.",
        pl: "Odpowiedź trafi do agenta i zostanie w rozmowie. Nie wpisuj haseł ani kluczy.",
    }
    question_secret => {
        en: "The agent asks for a password or a key. Better Code does not pass those in a chat. Skip the question and set it up outside of the chat.",
        pl: "Agent prosi o hasło lub klucz. Better Code nie przekazuje ich w rozmowie. Pomiń pytanie i ustaw je poza rozmową.",
    }
    whole_number => { en: "Enter a whole number", pl: "Wpisz liczbę całkowitą" }
    number => { en: "Enter a number", pl: "Wpisz liczbę" }
    number_between(kind, min, max) => { en: "{kind} from {min} to {max}", pl: "{kind} od {min} do {max}" }
    number_from(kind, min) => { en: "{kind}, at least {min}", pl: "{kind}, co najmniej {min}" }
    number_to(kind, max) => { en: "{kind}, at most {max}", pl: "{kind}, co najwyżej {max}" }
    text_from(least) => { en: "Minimum length: {least} characters", pl: "Najmniejsza długość: {least} znaków" }
    text_between(least, most) => {
        en: "Allowed length: {least} to {most} characters",
        pl: "Dozwolona długość: od {least} do {most} znaków",
    }

    thinking => { en: "Thinking…", pl: "Myśli…" }
    arguments => { en: "Arguments", pl: "Argumenty" }

    // diff.rs
    // branches.rs
    branch_detached => { en: "no branch", pl: "bez gałęzi" }
    branch_change => { en: "Switch or create a branch", pl: "Zmień lub utwórz gałąź" }
    branch_search => { en: "Find or name a new branch", pl: "Znajdź albo nazwij nową gałąź" }
    branch_create(name) => { en: "Create {name}", pl: "Utwórz {name}" }
    branch_create_from(name) => { en: "from {name}", pl: "od {name}" }
    branch_none => { en: "No branches yet.", pl: "Nie ma jeszcze gałęzi." }
    branch_at_work => {
        en: "The agent is working in this repository. Switch the branch when it finishes, or stop it first.",
        pl: "Agent pracuje w tym repozytorium. Zmień gałąź, gdy skończy, albo najpierw go zatrzymaj.",
    }
    branch_switching => { en: "Switching…", pl: "Zmiana gałęzi…" }

    // changes.rs
    changes => { en: "Changes", pl: "Zmiany" }
    changes_uncommitted => { en: "Uncommitted", pl: "Niezatwierdzone" }
    changes_branch => { en: "Branch", pl: "Gałąź" }
    changes_since(base) => { en: "since {base}", pl: "od {base}" }
    changes_files(files) => plural {
        en: ["{files} file", "{files} files"],
        pl: ["{files} plik", "{files} pliki", "{files} plików"],
    }
    changes_none => { en: "No uncommitted changes.", pl: "Brak niezatwierdzonych zmian." }
    changes_no_base => {
        en: "There is no main branch to compare with.",
        pl: "Nie ma głównej gałęzi do porównania.",
    }
    changes_branch_none(base) => {
        en: "This branch has no commits that {base} doesn’t have.",
        pl: "Ta gałąź nie ma commitów, których nie ma {base}.",
    }
    changes_turn => {
        en: "Turn",
        pl: "Tura",
    }
    changes_turn_none => {
        en: "This turn changed no files.",
        pl: "Ta tura nie zmieniła plików.",
    }
    turn_changed(files) => plural {
        en: ["{files} file changed", "{files} files changed"],
        pl: ["{files} zmieniony plik", "{files} zmienione pliki", "{files} zmienionych plików"],
    }
    turn_undone(files) => plural {
        en: ["{files} file changed, undone", "{files} files changed, undone"],
        pl: ["{files} zmieniony plik, cofnięto", "{files} zmienione pliki, cofnięto", "{files} zmienionych plików, cofnięto"],
    }
    turn_changes_hint => {
        en: "Show what changed during this turn and undo it",
        pl: "Pokaż, co zmieniło się w tej turze, i cofnij to",
    }
    undo_pick(path) => { en: "Undo changes in {path}", pl: "Cofnij zmiany w {path}" }
    undo_files(files) => plural {
        en: ["Undo changes in {files} file", "Undo changes in {files} files"],
        pl: ["Cofnij zmiany w {files} pliku", "Cofnij zmiany w {files} plikach", "Cofnij zmiany w {files} plikach"],
    }
    redo_files(files) => plural {
        en: ["Bring back changes in {files} file", "Bring back changes in {files} files"],
        pl: ["Przywróć zmiany w {files} pliku", "Przywróć zmiany w {files} plikach", "Przywróć zmiany w {files} plikach"],
    }
    undo_none => {
        en: "Undo changes",
        pl: "Cofnij zmiany",
    }
    redo_none => {
        en: "Bring back changes",
        pl: "Przywróć zmiany",
    }
    undo_doing => {
        en: "Moving files…",
        pl: "Przenoszenie plików…",
    }
    undone(files) => plural {
        en: ["Undone in {files} file. You can bring the changes back.", "Undone in {files} files. You can bring the changes back."],
        pl: ["Cofnięto zmiany w {files} pliku. Możesz je przywrócić.", "Cofnięto zmiany w {files} plikach. Możesz je przywrócić.", "Cofnięto zmiany w {files} plikach. Możesz je przywrócić."],
    }
    redone(files) => plural {
        en: ["Brought back in {files} file.", "Brought back in {files} files."],
        pl: ["Przywrócono zmiany w {files} pliku.", "Przywrócono zmiany w {files} plikach.", "Przywrócono zmiany w {files} plikach."],
    }
    undo_is_undone => {
        en: "The changes of this turn are undone.",
        pl: "Zmiany z tej tury są cofnięte.",
    }
    undo_unsure(files) => plural {
        en: ["{files} file may not come from the agent, so it isn’t checked.", "{files} files may not come from the agent, so they aren’t checked."],
        pl: ["{files} plik może nie pochodzić od agenta, więc nie jest zaznaczony.", "{files} pliki mogą nie pochodzić od agenta, więc nie są zaznaczone.", "{files} plików może nie pochodzić od agenta, więc nie są zaznaczone."],
    }
    undo_stopped(files) => plural {
        en: ["{files} file stays as it is. Select it to see why.", "{files} files stay as they are. Select one to see why."],
        pl: ["{files} plik zostanie bez zmian. Wybierz go, aby zobaczyć powód.", "{files} pliki zostaną bez zmian. Wybierz plik, aby zobaczyć powód.", "{files} plików zostanie bez zmian. Wybierz plik, aby zobaczyć powód."],
    }
    undo_unrecorded(files) => plural {
        en: ["{files} file wasn’t recorded because it is too large or may hold a secret.", "{files} files weren’t recorded because they are too large or may hold a secret."],
        pl: ["{files} plik nie został zapisany, bo jest za duży albo może zawierać sekret.", "{files} pliki nie zostały zapisane, bo są za duże albo mogą zawierać sekret.", "{files} plików nie zostało zapisanych, bo są za duże albo mogą zawierać sekret."],
    }
    undo_head_moved => {
        en: "Commits and branch switches from this turn stay.",
        pl: "Commity i zmiany gałęzi z tej tury zostaną.",
    }
    undo_talk => {
        en: "Only files change. The conversation stays, and the agent isn’t told.",
        pl: "Zmienią się tylko pliki. Rozmowa zostanie, a agent nie dostanie informacji o cofnięciu.",
    }
    undo_unsaved(file) => {
        en: "{file} has unsaved text. Save or discard it first.",
        pl: "{file} ma niezapisany tekst. Najpierw go zapisz albo odrzuć.",
    }
    undo_at_work => {
        en: "The agent is working in this repository. Undo the changes when it finishes, or stop it first.",
        pl: "Agent pracuje w tym repozytorium. Cofnij zmiany, gdy skończy, albo najpierw go zatrzymaj.",
    }
    undo_file_changed => {
        en: "This file changed after the turn. It stays as it is, so nothing gets lost.",
        pl: "Ten plik zmienił się po tej turze. Zostanie bez zmian, żeby nic nie zginęło.",
    }
    undo_file_staged => {
        en: "The change is in the Git index. Unstage the file first to undo it.",
        pl: "Zmiana jest w indeksie Git. Aby ją cofnąć, najpierw usuń plik z indeksu.",
    }
    undo_file_unrecorded => {
        en: "The state before the turn isn’t known for sure. The file stays as it is.",
        pl: "Stan sprzed tury nie jest pewny. Plik zostanie bez zmian.",
    }
    undo_file_filtered => {
        en: "This repository converts the file with a Git filter. It stays as it is.",
        pl: "To repozytorium przetwarza ten plik filtrem Git. Zostanie bez zmian.",
    }
    undo_file_other => {
        en: "This can’t be undone here. It stays as it is.",
        pl: "Tego nie można tu cofnąć. Zostanie bez zmian.",
    }
    undo_file_edited => {
        en: "You also saved this file during the turn. Undoing removes your changes from that time too.",
        pl: "Ten plik był też zapisany przez Ciebie w czasie tury. Cofnięcie usunie również te zmiany.",
    }
    undo_file_late => {
        en: "Better Code closed during this turn. The change may come from the agent or from later work.",
        pl: "Better Code zamknięto w trakcie tej tury. Zmiana może pochodzić od agenta albo z późniejszej pracy.",
    }
    undo_late => {
        en: "Better Code closed during this turn, so these are all changes since it began. Choose what to undo.",
        pl: "Better Code zamknięto w trakcie tej tury, więc to wszystkie zmiany od jej początku. Zaznacz, co cofnąć.",
    }
    turn_late(files) => plural {
        en: ["{files} file changed since the start", "{files} files changed since the start"],
        pl: ["{files} zmieniony plik od początku tury", "{files} zmienione pliki od początku tury", "{files} zmienionych plików od początku tury"],
    }
    cut_banner(project) => {
        en: "Undoing changes in “{project}” was interrupted. Some files may be halfway.",
        pl: "Cofanie zmian w „{project}” zostało przerwane. Część plików może być w połowie drogi.",
    }
    cut_show => { en: "Show changes", pl: "Pokaż zmiany" }
    undo_file_unreported => {
        en: "The agent didn’t report this change. It may come from a command, another program or you.",
        pl: "Agent nie zgłosił tej zmiany. Może pochodzić z polecenia, innego programu albo od Ciebie.",
    }
    undo_cut(files) => plural {
        en: ["An undo was interrupted. It covers {files} file.", "An undo was interrupted. It covers {files} files."],
        pl: ["Cofanie zostało przerwane. Obejmuje {files} plik.", "Cofanie zostało przerwane. Obejmuje {files} pliki.", "Cofanie zostało przerwane. Obejmuje {files} plików."],
    }
    undo_finish => {
        en: "Finish",
        pl: "Dokończ",
    }
    undo_reverse => {
        en: "Put files back",
        pl: "Przywróć pliki",
    }
    undo_settled => {
        en: "Done. All files are in order.",
        pl: "Gotowe. Wszystkie pliki są w porządku.",
    }
    undo_kept(files) => {
        en: "These files changed in the meantime and stay as they are: {files}",
        pl: "Te pliki zmieniły się w międzyczasie i zostają bez zmian: {files}",
    }
    changes_nowhere => {
        en: "This folder isn’t in a Git repository, or Git isn’t installed.",
        pl: "Ten folder nie jest w repozytorium Git albo Git nie jest zainstalowany.",
    }
    changes_back => { en: "Back to the list", pl: "Wróć do listy" }
    changes_open_file => { en: "Open file", pl: "Otwórz plik" }
    changes_conflict => {
        en: "This file has a merge conflict. Both versions are between the <<<<<<< and >>>>>>> lines.",
        pl: "W tym pliku jest konflikt. Obie wersje są między liniami <<<<<<< i >>>>>>>.",
    }
    changes_unsaved => {
        en: "Your unsaved text in the editor isn’t included here.",
        pl: "Nie ma tu niezapisanego tekstu z edytora.",
    }
    changes_binary => { en: "This file isn’t text.", pl: "Ten plik nie jest tekstem." }
    changes_too_large => {
        en: "This file is too large to compare here (over 2 MB).",
        pl: "Ten plik jest za duży, żeby go tu porównać (ponad 2 MB).",
    }
    changes_other => {
        en: "This is a link or another repository, not a file.",
        pl: "To dowiązanie albo inne repozytorium, a nie plik.",
    }
    changes_same_text => {
        en: "The text is the same. Only the line endings or the permissions differ.",
        pl: "Tekst jest taki sam. Różnią się tylko końce linii albo uprawnienia.",
    }
    changes_renamed_only => {
        en: "Only the name changed.",
        pl: "Zmieniła się tylko nazwa.",
    }
    commit_all_files => { en: "All files", pl: "Wszystkie pliki" }
    commit_pick(file) => { en: "Commit {file}", pl: "Zatwierdź {file}" }
    commit_message => { en: "Commit message", pl: "Opis commita" }
    commit_files(files) => plural {
        en: ["Commit {files} file", "Commit {files} files"],
        pl: ["Zatwierdź {files} plik", "Zatwierdź {files} pliki", "Zatwierdź {files} plików"],
    }
    commit_none => { en: "Commit", pl: "Zatwierdź" }
    commit_hint => {
        en: "Check the files for the commit and write a message.",
        pl: "Zaznacz pliki do commita i wpisz jego opis.",
    }
    committing => { en: "Committing…", pl: "Zatwierdzanie…" }
    committed(name) => { en: "Commit {name} is ready.", pl: "Commit {name} gotowy." }
    commit_unsaved(file) => {
        en: "{file} has unsaved text. It won’t be in the commit.",
        pl: "{file} ma niezapisany tekst. Nie będzie go w commicie.",
    }
    push => { en: "Push", pl: "Wypchnij" }
    push_count(commits) => { en: "Push ({commits})", pl: "Wypchnij ({commits})" }
    push_no_remote => {
        en: "This repository has no remote to push to.",
        pl: "To repozytorium nie ma zdalnego, do którego można wypchnąć.",
    }
    push_nothing => {
        en: "There are no new commits to push.",
        pl: "Nie ma nowych commitów do wypchnięcia.",
    }
    push_title(commits) => plural {
        en: ["Push {commits} commit?", "Push {commits} commits?"],
        pl: ["Wypchnąć {commits} commit?", "Wypchnąć {commits} commity?", "Wypchnąć {commits} commitów?"],
    }
    push_to(to) => { en: "To {to}", pl: "Do {to}" }
    push_branch_title => {
        en: "Create this branch on the server?",
        pl: "Utworzyć tę gałąź na serwerze?",
    }
    push_new_branch => {
        en: "The branch isn’t on the server yet.",
        pl: "Tej gałęzi nie ma jeszcze na serwerze.",
    }
    push_more(commits) => { en: "and {commits} more", pl: "i jeszcze {commits}" }
    push_behind(commits) => plural {
        en: ["The server has {commits} commit that you don’t have, so it will probably refuse.", "The server has {commits} commits that you don’t have, so it will probably refuse."],
        pl: ["Serwer ma {commits} commit, którego nie masz, więc pewnie odmówi.", "Serwer ma {commits} commity, których nie masz, więc pewnie odmówi.", "Serwer ma {commits} commitów, których nie masz, więc pewnie odmówi."],
    }
    pushing => { en: "Pushing…", pl: "Wypychanie…" }
    pushed(to) => { en: "Pushed to {to}.", pl: "Wypchnięto do {to}." }
    changes_empty_file => { en: "The file is empty.", pl: "Plik jest pusty." }
    unchanged_lines(lines) => { en: "⋯ unchanged: {lines}", pl: "⋯ bez zmian: {lines}" }

    // failure.rs
    startup_error_title => {
        en: "Better Code · startup error",
        pl: "Better Code · błąd uruchomienia",
    }
    close => { en: "Close", pl: "Zamknij" }

    // files.rs
    binary_file => {
        en: "Binary file, or text not encoded as UTF-8.",
        pl: "Plik binarny albo w kodowaniu innym niż UTF-8.",
    }
    file_too_large => { en: "The file is larger than 2 MB.", pl: "Plik jest większy niż 2 MB." }
    loading => { en: "Loading…", pl: "Wczytywanie…" }
    no_agent_files => {
        en: "The agent has not created any files yet.",
        pl: "Agent nie utworzył jeszcze żadnych plików.",
    }
    empty_folder => { en: "The folder is empty.", pl: "Folder jest pusty." }
    back_to_files => { en: "Back to the file list", pl: "Wróć do listy plików" }
    close_file => { en: "Close the file", pl: "Zamknij plik" }
    pick_file => { en: "Choose a file from the list.", pl: "Wybierz plik z listy." }
    chat_files => { en: "Chat files", pl: "Pliki rozmowy" }
    refresh => { en: "Refresh", pl: "Odśwież" }

    // editor.rs
    file_missing => { en: "The file no longer exists.", pl: "Tego pliku już nie ma." }
    discard => { en: "Discard", pl: "Odrzuć" }
    trust_title(name) => { en: "Do you trust the folder {name}?", pl: "Czy ufasz folderowi {name}?" }
    trust_text => {
        en: "The agent, the terminal, Git and code hints can start programs and use settings found in it. Until you trust it, you can only view and edit its files.",
        pl: "Agent, terminal, Git i podpowiedzi kodu mogą uruchamiać programy i korzystać z ustawień, które w nim są. Dopóki mu nie zaufasz, możesz tylko przeglądać i edytować pliki.",
    }
    trust_folder => { en: "Trust the folder", pl: "Ufam temu folderowi" }
    trust_only_view => { en: "Only view files", pl: "Tylko przeglądaj pliki" }
    trust_note => {
        en: "Files only: you have not marked this folder as trusted, so the agent, the terminal, Git and code hints are off.",
        pl: "Tylko pliki: ten folder nie jest oznaczony jako zaufany, więc agent, terminal, Git i podpowiedzi kodu są wyłączone.",
    }
    trust_ask => { en: "Trust the folder…", pl: "Zaufaj folderowi…" }
    trust_not_saved(error) => {
        en: "The trust in the folder was not saved, so you will be asked again after a restart: {error}",
        pl: "Nie zapisano zaufania do folderu, więc po ponownym uruchomieniu zapytamy znowu: {error}",
    }
    closing_title => { en: "Close Better Code?", pl: "Zamknąć Better Code?" }
    closing_chat(title) => {
        en: "The agent is still working in “{title}”.",
        pl: "Agent jeszcze pracuje w rozmowie „{title}”.",
    }
    closing_chats(count) => plural {
        en: ["An agent is working in {count} chat.", "Agents are working in {count} chats."],
        pl: ["Agent pracuje w {count} rozmowie.", "Agenci pracują w {count} rozmowach.", "Agenci pracują w {count} rozmowach."],
    }
    closing_terminals(count) => plural {
        en: ["A program is running in the terminal.", "Programs are running in {count} terminals."],
        pl: ["W terminalu działa program.", "Programy działają w {count} terminalach.", "Programy działają w {count} terminalach."],
    }
    closing_stops => { en: "Closing the app stops this work.", pl: "Zamknięcie aplikacji przerwie tę pracę." }
    closing_anyway => { en: "Close anyway", pl: "Zamknij mimo to" }
    unsaved_title(name) => {
        en: "Save the changes in {name}?",
        pl: "Zapisać zmiany w pliku {name}?",
    }
    unsaved_text => {
        en: "Changes you do not save will be lost.",
        pl: "Niezapisane zmiany przepadną.",
    }
    file_changed_on_disk => {
        en: "The file changed on disk while you were editing it. Nothing was overwritten.",
        pl: "Plik zmienił się na dysku w trakcie edycji. Nic nie zostało nadpisane.",
    }
    file_deleted_on_disk => {
        en: "The file was deleted from disk while you were editing it.",
        pl: "Plik został usunięty z dysku w trakcie edycji.",
    }
    file_replaced_on_disk => {
        en: "The file on disk is now too large or is not text. Copy your text elsewhere to keep it.",
        pl: "Plik na dysku jest teraz za duży albo nie jest tekstem. Aby zachować swój tekst, skopiuj go w inne miejsce.",
    }
    show_differences => { en: "Show differences", pl: "Pokaż różnice" }
    hide_differences => { en: "Back to editing", pl: "Wróć do edycji" }
    load_from_disk => { en: "Load from disk", pl: "Wczytaj z dysku" }
    discard_mine => { en: "Discard my changes", pl: "Odrzuć moje zmiany" }
    save_mine => { en: "Save my version", pl: "Zapisz moją wersję" }

    // identity.rs
    about_claude => {
        en: "Runs the Claude Code installed on this computer",
        pl: "Uruchamia lokalnie zainstalowany Claude Code",
    }
    about_codex => {
        en: "Runs OpenAI's Codex installed on this computer",
        pl: "Uruchamia lokalnie zainstalowany Codex od OpenAI",
    }
    about_kilo => {
        en: "Runs the Kilo Code CLI installed on this computer",
        pl: "Uruchamia lokalnie zainstalowany Kilo Code CLI",
    }
    about_acp => {
        en: "An ACP agent that runs on this computer",
        pl: "Agent ACP uruchamiany lokalnie",
    }
    terms_anthropic => { en: "Anthropic terms", pl: "Warunki Anthropic" }
    terms_claude_code => {
        en: "Claude Code: legal and compliance",
        pl: "Claude Code: zasady prawne i zgodność",
    }
    terms_openai => { en: "OpenAI terms", pl: "Warunki OpenAI" }
    terms_kilo => { en: "Kilo Code terms", pl: "Warunki Kilo Code" }

    // lib.rs
    finished_without_text => {
        en: "The agent finished its turn without any text.",
        pl: "Agent zakończył turę bez tekstu.",
    }
    stopped => { en: "Stopped.", pl: "Zatrzymano." }
    agent_failed => {
        en: "The agent stopped its answer or reached a limit.",
        pl: "Agent przerwał odpowiedź lub osiągnął limit.",
    }
    interrupted => {
        en: "Interrupted: the agent or the application quit before the end of the answer. The message will not be sent again.",
        pl: "Przerwano: agent lub aplikacja zakończyli pracę przed końcem odpowiedzi. Wiadomość nie zostanie wysłana ponownie.",
    }
    new_chat => { en: "New chat", pl: "Nowa rozmowa" }
    temporary_session => { en: "Temporary session", pl: "Sesja tymczasowa" }
    disconnected => { en: "Disconnected", pl: "Rozłączono" }
    connecting => { en: "Connecting…", pl: "Łączenie…" }
    stopping => { en: "Stopping…", pl: "Zatrzymywanie…" }
    waiting_for_you => { en: "Waiting for your decision", pl: "Czeka na Twoją decyzję" }
    answering => { en: "Answering…", pl: "Odpowiada…" }
    connected => { en: "Connected to the adapter", pl: "Połączono z adapterem" }
    stopped_before_sending => { en: "Stopped before sending.", pl: "Zatrzymano przed wysłaniem." }
    choice_gone(now) => {
        en: "The agent no longer offers the earlier choice. Now: {now}.",
        pl: "Agent nie oferuje już wcześniejszego wyboru. Teraz: {now}.",
    }
    chat_not_loaded(error) => {
        en: "The chat could not be loaded: {error:#}",
        pl: "Nie udało się wczytać rozmowy: {error:#}",
    }
    files_width_not_saved(error) => {
        en: "The width of the file panel was not saved: {error:#}",
        pl: "Nie udało się zapisać szerokości panelu plików: {error:#}",
    }
    theme_not_saved(error) => {
        en: "The theme was not saved: {error:#}",
        pl: "Nie udało się zapisać motywu: {error:#}",
    }
    model_not_saved(error) => {
        en: "The model was not saved: {error:#}",
        pl: "Nie udało się zapisać modelu: {error:#}",
    }
    choose_project_folder => { en: "Choose a project folder", pl: "Wybierz folder projektu" }
    connection_lost => {
        en: "Lost connection to the agent.",
        pl: "Utracono połączenie z agentem.",
    }
    age_minutes(minutes) => { en: "{minutes} min", pl: "{minutes} min" }
    age_weeks(weeks) => { en: "{weeks} wk", pl: "{weeks} tyg." }
    age_months(months) => { en: "{months} mo", pl: "{months} mies." }
    effort_name => { en: "effort", pl: "wysiłek" }

    // menus.rs
    menu_settings => { en: "Settings…", pl: "Ustawienia…" }
    menu_hide => { en: "Hide Better Code", pl: "Ukryj Better Code" }
    menu_hide_others => { en: "Hide Others", pl: "Ukryj pozostałe" }
    menu_show_all => { en: "Show All", pl: "Pokaż wszystkie" }
    menu_quit => { en: "Quit Better Code", pl: "Zakończ Better Code" }
    menu_file => { en: "File", pl: "Plik" }
    menu_open_folder => { en: "Open Folder…", pl: "Otwórz folder…" }
    menu_rename_chat => { en: "Rename Chat", pl: "Zmień nazwę rozmowy" }
    menu_pin_chat => { en: "Pin or Unpin Chat", pl: "Przypnij lub odepnij rozmowę" }
    menu_jump => { en: "Search Everywhere…", pl: "Szukaj wszędzie…" }
    menu_find => { en: "Find in Chat…", pl: "Znajdź w rozmowie…" }
    menu_terminal => { en: "Terminal", pl: "Terminal" }
    menu_save => { en: "Save", pl: "Zapisz" }
    menu_close_window => { en: "Close Window", pl: "Zamknij okno" }
    menu_edit => { en: "Edit", pl: "Edycja" }
    menu_undo => { en: "Undo", pl: "Cofnij" }
    menu_redo => { en: "Redo", pl: "Przywróć" }
    menu_cut => { en: "Cut", pl: "Wytnij" }
    menu_copy => { en: "Copy", pl: "Kopiuj" }
    menu_paste => { en: "Paste", pl: "Wklej" }
    menu_select_all => { en: "Select All", pl: "Zaznacz wszystko" }
    menu_window => { en: "Window", pl: "Okno" }
    menu_minimize => { en: "Minimize", pl: "Minimalizuj" }
    menu_zoom => { en: "Zoom", pl: "Powiększ" }

    // attachments.rs
    attach => { en: "Attach files", pl: "Dołącz pliki" }
    attach_as_file => { en: "Attach as a file", pl: "Dołącz jako plik" }
    message_too_long(count, max) => {
        en: "The message has {count} characters and can have up to {max}. Shorten it or attach the text as a file.",
        pl: "Długość wiadomości: {count} znaków, najwyżej {max}. Skróć ją albo dołącz tekst jako plik.",
    }
    remove_attachment => { en: "Remove the attachment", pl: "Usuń załącznik" }
    attaching(count) => { en: "Adding: {count}", pl: "Dodawanie: {count}" }
    no_images(agent) => {
        en: "{agent} does not accept images.",
        pl: "{agent} nie przyjmuje obrazów.",
    }
    more_errors(count) => { en: "And more: {count}", pl: "I jeszcze: {count}" }

    // queue.rs
    already_sent => {
        en: "This message was already sent or removed.",
        pl: "Ta wiadomość została już wysłana lub usunięta.",
    }
    chat_not_saved_yet => {
        en: "The chat is not saved yet.",
        pl: "Rozmowa nie jest jeszcze zapisana.",
    }
    not_queued(reason) => {
        en: "The message was not added to the queue. {reason}",
        pl: "Nie dodano wiadomości do kolejki. {reason}",
    }
    queue_not_saved(error) => {
        en: "The change to the queue was not saved: {error:#}",
        pl: "Nie udało się zapisać zmiany w kolejce: {error:#}",
    }
    queue_count(count) => { en: "Queue: {count}", pl: "Kolejka: {count}" }
    resuming => { en: "Resuming…", pl: "Wznawianie…" }
    queue_paused(reason) => { en: "Paused. {reason}", pl: "Wstrzymana. {reason}" }
    queue_next => {
        en: "The next one is sent when the answer ends.",
        pl: "Następna wyśle się po zakończeniu odpowiedzi.",
    }
    resume => { en: "Resume", pl: "Wznów" }
    edit => { en: "Edit", pl: "Zmień" }
    remove_from_queue => { en: "Remove from the queue", pl: "Usuń z kolejki" }
    edit_not_saved(sent) => {
        en: "{sent} The change was not saved.",
        pl: "{sent} Zmiana nie została zapisana.",
    }
    discard_change => { en: "Discard change", pl: "Odrzuć zmianę" }
    cancel => { en: "Cancel", pl: "Anuluj" }
    move_to_composer => { en: "Move to the message field", pl: "Przenieś do pola wiadomości" }
    save => { en: "Save", pl: "Zapisz" }

    // settings.rs
    not_affiliated => {
        en: "Better Code is not affiliated with Anthropic, OpenAI or Kilo Code. Prompts go directly to the provider you choose, under its terms.",
        pl: "Better Code nie jest powiązany z Anthropic, OpenAI ani Kilo Code. Prompty trafiają bezpośrednio do wybranego dostawcy na jego warunkach.",
    }
    providers => { en: "Providers", pl: "Dostawcy" }
    appearance => { en: "Appearance", pl: "Wygląd" }
    updates => { en: "Updates", pl: "Aktualizacje" }
    checking => { en: "Checking…", pl: "Sprawdzanie…" }
    checking_detail => {
        en: "Checking the installation and the sign-in.",
        pl: "Sprawdzam instalację i logowanie.",
    }
    provider_off => { en: "Off", pl: "Wyłączony" }
    provider_off_detail => {
        en: "Not offered in the model menu and starts no new chats.",
        pl: "Nie pojawia się w wyborze modelu i nie zaczyna nowych rozmów.",
    }
    node_too_old(node, version) => {
        en: "Node.js {node} or newer is needed (found {version})",
        pl: "Potrzebny jest Node.js {node} lub nowszy (znaleziono {version})",
    }
    node_too_old_detail(provider) => {
        en: "{provider} runs on Node.js, a free program you install yourself. Yours is too old: install a newer version over it.",
        pl: "{provider} działa na Node.js, darmowym programie, który instalujesz samodzielnie. Twoja wersja jest za stara: zainstaluj nowszą.",
    }
    node_missing => { en: "Node.js is needed", pl: "Potrzebny jest Node.js" }
    node_missing_detail(provider) => {
        en: "{provider} runs on Node.js, a free program you install yourself. Claude and Kilo Code do not need it.",
        pl: "{provider} działa na Node.js, darmowym programie, który instalujesz samodzielnie. Claude i Kilo Code go nie potrzebują.",
    }
    not_installed => { en: "Not installed", pl: "Nie zainstalowano" }
    not_installed_detail => {
        en: "You will see what is downloaded, and from where, before it starts.",
        pl: "Zanim zacznie się pobieranie, zobaczysz, co i skąd zostanie pobrane.",
    }
    not_signed_in => { en: "Not signed in", pl: "Niezalogowany" }
    sign_in_or_key => {
        en: "Enter an API key or sign in with the provider's tool.",
        pl: "Podaj klucz API lub zaloguj się narzędziem dostawcy.",
    }
    sign_in_with_tool => {
        en: "Sign in with the provider's tool.",
        pl: "Zaloguj się narzędziem dostawcy.",
    }
    needs_attention => { en: "Needs attention", pl: "Wymaga uwagi" }
    key_saved => { en: "Key saved", pl: "Klucz zapisany" }
    api_key => { en: "API key", pl: "Klucz API" }
    ready => { en: "Ready", pl: "Gotowy" }
    signed_in => { en: "Signed in", pl: "Zalogowano" }
    checked_now => { en: "Checked just now", pl: "Sprawdzono przed chwilą" }
    checked_minutes(minutes) => {
        en: "Checked {minutes} min ago",
        pl: "Sprawdzono {minutes} min temu",
    }
    checked_hours(hours) => { en: "Checked {hours} h ago", pl: "Sprawdzono {hours} godz. temu" }
    checked_yesterday => { en: "Checked yesterday", pl: "Sprawdzono wczoraj" }
    check_failed(error) => {
        en: "The status could not be checked: {error:#}",
        pl: "Nie udało się sprawdzić stanu: {error:#}",
    }
    setting_not_saved(error) => {
        en: "The setting was not saved: {error:#}",
        pl: "Nie udało się zapisać ustawienia: {error:#}",
    }
    installed_checking => {
        en: "Installed. Checking the status…",
        pl: "Zainstalowano. Sprawdzam stan…",
    }
    install_cancelled => { en: "Installation cancelled.", pl: "Instalację anulowano." }
    finish_sign_in => {
        en: "Finish signing in using the terminal window, then click “Check again”.",
        pl: "Dokończ logowanie w oknie terminala, potem kliknij „Sprawdź ponownie”.",
    }
    no_terminal_sign_in => {
        en: "The terminal could not be opened. Run this command yourself, then click “Check again”.",
        pl: "Nie udało się otworzyć terminala. Uruchom to polecenie samodzielnie, potem kliknij „Sprawdź ponownie”.",
    }
    signed_in_checking => {
        en: "Signed in. Checking the status…",
        pl: "Zalogowano. Sprawdzam stan…",
    }
    signed_out => { en: "Signed out.", pl: "Wylogowano." }
    finish_sign_out => {
        en: "Finish signing out using the terminal window, then click “Check again”.",
        pl: "Dokończ wylogowanie w oknie terminala, potem kliknij „Sprawdź ponownie”.",
    }
    back_to_chat => { en: "Back to the chat", pl: "Wróć do rozmowy" }
    settings => { en: "Settings", pl: "Ustawienia" }
    providers_intro => {
        en: "Turn on a provider, install it and choose how to sign in.",
        pl: "Włącz dostawcę, zainstaluj go i wybierz sposób logowania.",
    }
    theme_choice_not_saved(error) => {
        en: "The choice was not saved in settings.json: {error}",
        pl: "Nie zapisano wyboru w settings.json: {error}",
    }
    appearance_intro => {
        en: "Themes for dark and light mode. The choice applies at once; the theme of the other mode applies when you switch the color mode. You can load the JSON file of a VS Code theme. Your own themes are JSON files in the themes folder of the configuration folder.",
        pl: "Motyw dla trybu ciemnego i jasnego. Wybór działa od razu. Drugi tryb zastosuje się po przełączeniu trybu kolorów. Możesz wczytać plik JSON motywu z VS Code. Własne motywy to pliki JSON w folderze themes w katalogu konfiguracji.",
    }
    load_vscode_theme => { en: "Load VS Code theme…", pl: "Wczytaj motyw VS Code…" }
    load_theme => { en: "Load theme", pl: "Wczytaj motyw" }
    theme_loaded(name) => { en: "Loaded and applied: {name}", pl: "Wczytano i włączono: {name}" }
    reload => { en: "Reload", pl: "Wczytaj ponownie" }
    themes_problem => {
        en: "Some of it could not be loaded. The previous colors were kept.",
        pl: "Nie wszystko udało się wczytać. Zachowano poprzednie kolory.",
    }
    dark_mode => { en: "Dark mode", pl: "Tryb ciemny" }
    light_mode => { en: "Light mode", pl: "Tryb jasny" }
    builtin_theme(mode) => { en: "{mode} · built in", pl: "{mode} · wbudowany" }
    turn_provider_off => { en: "Turn the provider off", pl: "Wyłącz dostawcę" }
    turn_provider_on => { en: "Turn the provider on", pl: "Włącz dostawcę" }
    download_node => { en: "Open nodejs.org", pl: "Otwórz nodejs.org" }
    node_steps => {
        en: "Download the installer marked LTS for your system, run it and come back here. Better Code will notice Node.js by itself.",
        pl: "Pobierz instalator oznaczony LTS dla swojego systemu, uruchom go i wróć tutaj. Better Code sam zauważy Node.js.",
    }
    turn_on_to_check => {
        en: "Turn it on with the switch in the list to check the installation and sign-in.",
        pl: "Włącz go przełącznikiem na liście, aby sprawdzić instalację i logowanie.",
    }
    check_again => { en: "Check again", pl: "Sprawdź ponownie" }
    full_check => {
        en: "Full check: opens a trial session without a prompt",
        pl: "Pełne sprawdzenie: otwiera próbną sesję bez promptu",
    }
    install_question(label) => {
        en: "Install {label}?",
        pl: "Zainstalować {label}?",
    }
    program_explained => {
        en: "Nothing has been downloaded yet. After you confirm, Better Code downloads the file below, the official program from its publisher, checks that its checksum matches and unpacks it to the application's folder. Nothing else on the computer changes.",
        pl: "Nic jeszcze nie zostało pobrane. Po potwierdzeniu Better Code pobierze poniższy plik, oficjalny program od jego twórców, sprawdzi zgodność sumy kontrolnej i rozpakuje go do folderu aplikacji. Nic innego na komputerze się nie zmieni.",
    }
    packages_explained => {
        en: "Nothing has been downloaded yet. After you confirm, npm from your Node.js downloads the packages below, checks their checksums and puts them in the application's folder. Their install scripts do not run, and your global npm packages stay as they are.",
        pl: "Nic jeszcze nie zostało pobrane. Po potwierdzeniu npm z Twojego Node.js pobierze poniższe pakiety, sprawdzi ich sumy kontrolne i umieści je w folderze aplikacji. Ich skrypty instalacyjne się nie uruchomią, a globalne pakiety npm zostaną bez zmian.",
    }
    plan_version => { en: "Version", pl: "Wersja" }
    plan_publisher => { en: "Publisher", pl: "Wydawca" }
    plan_page => { en: "Release page", pl: "Strona wydania" }
    plan_size => { en: "Download", pl: "Do pobrania" }
    plan_files(n) => plural {
        en: ["{n} file to download, with its address and checksum:", "{n} files to download, with their addresses and checksums:"],
        pl: ["{n} plik do pobrania, z adresem i sumą kontrolną:", "{n} pliki do pobrania, z adresami i sumami kontrolnymi:", "{n} plików do pobrania, z adresami i sumami kontrolnymi:"],
    }
    plan_command => { en: "Command to run:", pl: "Polecenie do uruchomienia:" }
    target_folder => { en: "Folder", pl: "Folder" }
    provider_terms_apply => {
        en: "The provider's terms apply:",
        pl: "Obowiązują warunki dostawcy:",
    }
    install => { en: "Install", pl: "Zainstaluj" }
    install_confirm => { en: "Download and install", pl: "Pobierz i zainstaluj" }
    starting_download => { en: "Starting the download…", pl: "Zaczynam pobieranie…" }
    downloading_program(received, total) => {
        en: "Downloading… {received} of {total} MB",
        pl: "Pobieranie… {received} z {total} MB",
    }
    verifying_program => { en: "Checking the checksum…", pl: "Sprawdzam sumę kontrolną…" }
    unpacking_program => { en: "Unpacking…", pl: "Rozpakowuję…" }
    installing => {
        en: "npm is downloading and checking the packages…",
        pl: "npm pobiera i sprawdza pakiety…",
    }
    reinstall => { en: "Reinstall", pl: "Zainstaluj ponownie" }
    shows_plan => {
        en: "Shows what will be downloaded and asks before it starts",
        pl: "Pokaże, co zostanie pobrane, i zapyta przed rozpoczęciem",
    }
    reinstall_hint => {
        en: "Repairs a broken installation with the version this application was tested with.",
        pl: "Naprawia uszkodzoną instalację wersją, z którą sprawdzono tę aplikację.",
    }
    installation => { en: "Installation", pl: "Instalacja" }
    adapter_not_installed => { en: "not installed", pl: "nie zainstalowano" }
    old_installation => {
        en: "An older, shared installation (agents/v1). Reinstalling moves the provider to its own folder.",
        pl: "Starsza, wspólna instalacja (agents/v1). Ponowna instalacja przeniesie dostawcę do jego własnego folderu.",
    }
    kilo_key_hint => {
        en: "Enter a Kilo Gateway key. A saved Kilo sign-in takes precedence. While a key is saved, Kilo ignores the project's configuration.",
        pl: "Wpisz klucz Kilo Gateway. Zapisane logowanie Kilo ma pierwszeństwo. Gdy klucz jest zapisany, Kilo pomija konfigurację projektu.",
    }
    delete_key_question(label) => {
        en: "Delete the API key for {label} from the system credential store?",
        pl: "Usunąć klucz API dla {label} z systemowego magazynu kluczy?",
    }
    delete_key => { en: "Delete key", pl: "Usuń klucz" }
    delete => { en: "Delete", pl: "Usuń" }
    saving_changes => { en: "Saving changes…", pl: "Zapisywanie zmian…" }
    no_key => { en: "No key", pl: "Brak klucza" }
    key_storage => {
        en: " · System credential store. Changes apply to new connections.",
        pl: " · Systemowy magazyn kluczy. Zmiany dotyczą nowych połączeń.",
    }
    kilo_use_key => {
        en: "To use the key instead of the account, sign out in a terminal with kilo auth logout.",
        pl: "Aby użyć klucza zamiast konta, wyloguj się w terminalu poleceniem kilo auth logout.",
    }
    key_in_use => {
        en: "The adapter will use the API key for new connections. To go back to signing in with an account, delete the key.",
        pl: "Adapter użyje klucza API przy nowym połączeniu. Aby wrócić do logowania przez konto, usuń klucz.",
    }
    sign_in_section => { en: "Sign-in", pl: "Logowanie" }
    signed_in_hint => {
        en: "Signed in. The provider's tool keeps the sign-in data, not Better Code.",
        pl: "Zalogowano. Dane logowania przechowuje narzędzie dostawcy, nie Better Code.",
    }
    sign_in_hint => {
        en: "The provider's tool signs you in, its own way. Better Code does not see your sign-in data.",
        pl: "Logowanie wykonuje narzędzie dostawcy, jego własnym przepływem. Better Code nie widzi Twoich danych logowania.",
    }
    sign_in_question(method) => { en: "Sign in: {method}?", pl: "Zalogować: {method}?" }
    opens_terminal => {
        en: "A terminal window will open with this command of the provider:",
        pl: "Otworzy się okno terminala z tym poleceniem dostawcy:",
    }
    open_terminal => { en: "Open terminal", pl: "Otwórz terminal" }
    finish_in_browser(label) => {
        en: "Finish signing in using the browser that {label} opened…",
        pl: "Dokończ logowanie w przeglądarce, którą otworzył {label}…",
    }
    opening_terminal => { en: "Opening the terminal…", pl: "Otwieranie terminala…" }
    sign_out_question(label) => {
        en: "Sign out of {label} on this computer?",
        pl: "Wylogować {label} na tym komputerze?",
    }
    sign_out_explained => {
        en: "Your chats stay. New messages will need you to sign in again.",
        pl: "Rozmowy zostaną. Nowe wiadomości będą wymagały ponownego logowania.",
    }
    sign_out => { en: "Sign out", pl: "Wyloguj" }
    signing_out => { en: "Signing out…", pl: "Wylogowywanie…" }
    sign_in_terminal => { en: "Sign in via terminal", pl: "Zaloguj w terminalu" }
    sign_in => { en: "Sign in", pl: "Zaloguj" }
    sign_out_with_tool => {
        en: "You sign out with the provider's tool.",
        pl: "Wylogujesz się narzędziem dostawcy.",
    }
    copy_command => { en: "Copy command", pl: "Kopiuj polecenie" }

    // updates.rs
    mode_automatic => { en: "Automatic", pl: "Automatycznie" }
    mode_automatic_detail => {
        en: "Checks every hour, downloads in the background and installs when you quit.",
        pl: "Sprawdza co godzinę, pobiera w tle i instaluje przy wyjściu.",
    }
    mode_notify => { en: "Only notify", pl: "Tylko powiadamiaj" }
    mode_notify_detail => {
        en: "Checks every hour and waits for you to download a new version.",
        pl: "Sprawdza co godzinę i czeka, aż pobierzesz nową wersję.",
    }
    mode_manual => { en: "Manual", pl: "Ręcznie" }
    mode_manual_detail => {
        en: "Checks only when you click “Check now”.",
        pl: "Sprawdza tylko po kliknięciu „Sprawdź teraz”.",
    }
    just_now => { en: "just now", pl: "przed chwilą" }
    minutes_ago(minutes) => { en: "{minutes} min ago", pl: "{minutes} min temu" }
    hours_ago(hours) => { en: "{hours} h ago", pl: "{hours} godz. temu" }
    retry_soon => { en: " Trying again shortly.", pl: " Ponowna próba za chwilę." }
    retry_in(minutes) => {
        en: " Trying again in {minutes} min.",
        pl: " Ponowna próba za {minutes} min.",
    }
    up_to_date => { en: "You have the latest version.", pl: "Masz najnowszą wersję." }
    never_checked => { en: "Not checked yet.", pl: "Jeszcze nie sprawdzono." }
    version_available(version) => {
        en: "Version {version} is available.",
        pl: "Dostępna wersja {version}.",
    }
    version_downloading(version, percent) => {
        en: "Downloading version {version}: {percent}%.",
        pl: "Pobieranie wersji {version}: {percent}%.",
    }
    version_verifying(version) => {
        en: "Checking the signature of version {version}…",
        pl: "Sprawdzanie podpisu wersji {version}…",
    }
    version_ready(version) => {
        en: "Version {version} is ready. It installs when you quit.",
        pl: "Wersja {version} gotowa. Zainstaluje się przy wyjściu.",
    }
    version_downloaded(version, path) => {
        en: "Version {version} is downloaded and verified. This installation does not update itself: install the package from {path}.",
        pl: "Wersja {version} pobrana i sprawdzona. Ta instalacja nie aktualizuje się sama: zainstaluj paczkę z {path}.",
    }
    version_applying(version, restart) => {
        en: "Version {version} installs after closing{restart}.",
        pl: "Wersja {version} instaluje się po zamknięciu{restart}.",
    }
    and_restarts => { en: " and restarts", pl: " i uruchomi ponownie" }
    mode_not_saved(error) => {
        en: "The mode was not saved: {error}",
        pl: "Nie udało się zapisać trybu: {error}",
    }
    pill_available(version) => {
        en: "Version {version} available",
        pl: "Dostępna wersja {version}",
    }
    pill_downloading(version) => { en: "Downloading {version}", pl: "Pobieranie {version}" }
    pill_verifying(version) => { en: "Verifying {version}", pl: "Sprawdzanie {version}" }
    pill_ready(version) => { en: "Version {version} ready", pl: "Wersja {version} gotowa" }
    on_exit => { en: "On quit", pl: "Przy wyjściu" }
    downloaded => { en: "Downloaded", pl: "Pobrana" }
    pill_installing(version) => { en: "Installing {version}", pl: "Instalowanie {version}" }
    restart_waits => {
        en: "It will restart when the agent finishes.",
        pl: "Uruchomię ponownie, gdy agent skończy.",
    }
    cancel_restart => { en: "Cancel restart", pl: "Anuluj ponowne uruchomienie" }
    restart_now => { en: "Restart now", pl: "Uruchom ponownie teraz" }
    installed_version => { en: "Installed version", pl: "Zainstalowana wersja" }
    last_check => { en: "Last check", pl: "Ostatnie sprawdzenie" }
    not_yet => { en: "not yet", pl: "jeszcze nie" }
    state => { en: "Status", pl: "Stan" }
    waiting_for => { en: "Waiting for", pl: "Czeka na" }
    check_now => { en: "Check now", pl: "Sprawdź teraz" }
    download => { en: "Download", pl: "Pobierz" }
    updates_intro => {
        en: "New versions from GitHub Releases. The signature of every package is checked before it is installed. Installation runs after you close the application, when no agent is working.",
        pl: "Nowe wersje z GitHub Releases. Każda paczka ma podpis sprawdzany przed instalacją. Instalacja odbywa się po zamknięciu aplikacji, gdy żaden agent nie pracuje.",
    }
    mode => { en: "Mode", pl: "Tryb" }
    whats_new(version) => { en: "What's new in {version}", pl: "Co nowego w {version}" }

    // usage.rs
    answer_cost(amount) => { en: "Cost of the answer  {amount}", pl: "Koszt odpowiedzi  {amount}" }
    tokens_short(count) => { en: "{count} tok.", pl: "{count} tok." }
    tokens(input, output) => {
        en: "Tokens  {input} in · {output} out",
        pl: "Tokeny  {input} wejście · {output} wyjście",
    }
    cache_read => { en: "Read from cache", pl: "Odczyt z pamięci podręcznej" }
    cache_write => { en: "Written to cache", pl: "Zapis do pamięci podręcznej" }
    reasoning => { en: "Reasoning", pl: "Rozumowanie" }
    limit => { en: "Limit", pl: "Limit" }
    resets(date, zone) => { en: "  ·  resets {date} {zone}", pl: "  ·  reset {date} {zone}" }
    limits_used(provider) => {
        en: "{provider} · limits used",
        pl: "{provider} · wykorzystanie limitów",
    }
    context(used, size) => {
        en: "Context  {used} of {size} tokens",
        pl: "Kontekst  {used} z {size} tokenów",
    }
    chat_cost => {
        en: "Total of the costs reported in this chat",
        pl: "Suma zgłoszonych kosztów rozmowy",
    }

    // view.rs
    chats => { en: "Chats", pl: "Rozmowy" }
    held_messages => {
        en: "Paused messages in chat queues.",
        pl: "Wstrzymane wiadomości w kolejkach rozmów.",
    }
    system_theme => {
        en: "System theme. Click to switch to light.",
        pl: "Motyw systemowy. Kliknij, żeby włączyć jasny.",
    }
    light_theme => {
        en: "Light theme. Click to switch to dark.",
        pl: "Motyw jasny. Kliknij, żeby włączyć ciemny.",
    }
    dark_theme => {
        en: "Dark theme. Click to go back to the system theme.",
        pl: "Motyw ciemny. Kliknij, żeby wrócić do systemowego.",
    }
    queue_paused_reason(reason) => {
        en: "Queue paused. {reason}",
        pl: "Kolejka wstrzymana. {reason}",
    }
    search_everywhere => { en: "Search…", pl: "Szukaj…" }
    jump_hint => { en: "Search chats, messages and actions", pl: "Szukaj rozmów, wiadomości i akcji" }
    jump_files => { en: "Show or hide files", pl: "Pokaż lub ukryj pliki" }
    jump_rename => { en: "Rename this chat", pl: "Zmień nazwę tej rozmowy" }
    jump_pin => { en: "Pin this chat", pl: "Przypnij tę rozmowę" }
    jump_unpin => { en: "Unpin this chat", pl: "Odepnij tę rozmowę" }
    nothing_found => { en: "Nothing found", pl: "Nic nie znaleziono" }
    found_turn(at, count) => { en: "{at} of {count}", pl: "{at} z {count}" }
    find_in_chat => { en: "Find in chat", pl: "Znajdź w rozmowie" }
    find_back => { en: "Previous match (⇧Enter)", pl: "Poprzednie trafienie (⇧Enter)" }
    find_next => { en: "Next match (Enter)", pl: "Następne trafienie (Enter)" }
    rename_chat => { en: "Rename", pl: "Zmień nazwę" }
    pin_chat => { en: "Pin to the top", pl: "Przypnij na górze" }
    unpin_chat => { en: "Unpin", pl: "Odepnij" }
    pinned_chats => { en: "Pinned", pl: "Przypięte" }
    archive_chat => { en: "Archive chat", pl: "Archiwizuj rozmowę" }
    no_project => { en: "No project", pl: "Bez projektu" }
    terminal_mac => { en: "Terminal (⌘J)", pl: "Terminal (⌘J)" }
    terminal_ctrl => { en: "Terminal (Ctrl+J)", pl: "Terminal (Ctrl+J)" }
    terminal_hide => { en: "Hide; programs go on", pl: "Ukryj; programy działają dalej" }
    terminal_end => { en: "End the shell and its programs", pl: "Zakończ powłokę i jej programy" }
    terminal_again => { en: "Start again", pl: "Uruchom ponownie" }
    terminal_ended => { en: "The shell ended.", pl: "Powłoka zakończyła działanie." }
    terminal_ended_code(code) => {
        en: "The shell ended with code {code}.",
        pl: "Powłoka zakończyła działanie z kodem {code}.",
    }
    // devices.rs
    device => { en: "Device", pl: "Urządzenie" }
    device_tip => { en: "Device: iOS simulators", pl: "Urządzenie: symulatory iOS" }
    devices_back => { en: "Back to the devices", pl: "Wróć do listy urządzeń" }
    device_home => { en: "Home screen", pl: "Ekran główny" }
    device_rotate => { en: "Rotate left", pl: "Obróć w lewo" }
    device_screenshot => { en: "Copy a screenshot", pl: "Kopiuj zrzut ekranu" }
    device_shut_down => { en: "Shut down", pl: "Wyłącz" }
    device_start => { en: "Start", pl: "Uruchom" }
    device_show => { en: "Show", pl: "Pokaż" }
    device_off => { en: "Off", pl: "Wyłączony" }
    device_on => { en: "Running", pl: "Uruchomiony" }
    device_starting => { en: "Starting…", pl: "Uruchamianie…" }
    device_stopping => { en: "Shutting down…", pl: "Wyłączanie…" }
    device_connecting => { en: "Connecting…", pl: "Łączenie…" }
    device_dark => { en: "Waiting for the picture…", pl: "Oczekiwanie na obraz…" }
    device_shut_down_question(name) => {
        en: "Shut down {name}? Everything running on it ends, also what Xcode or another program started.",
        pl: "Wyłączyć {name}? Wszystko, co na nim działa, zakończy się, także to, co uruchomił Xcode lub inny program.",
    }
    device_copied => {
        en: "Screenshot copied. You can paste it into a message.",
        pl: "Zrzut skopiowany. Możesz wkleić go do wiadomości.",
    }
    device_again => { en: "Connect again", pl: "Połącz ponownie" }
    device_crashed => {
        en: "The connection to the simulator stopped working. The simulator and Better Code keep running.",
        pl: "Połączenie z symulatorem przestało działać. Symulator i Better Code działają dalej.",
    }
    device_changed => {
        en: "This version of Xcode works differently than Better Code expects. For now open the simulator from Xcode, and update Better Code.",
        pl: "Ta wersja Xcode działa inaczej, niż oczekuje Better Code. Na razie otwórz symulator z Xcode i zaktualizuj Better Code.",
    }
    device_gone => {
        en: "The simulator is no longer running.",
        pl: "Symulator nie jest już uruchomiony.",
    }
    device_no_graphics => {
        en: "This Mac does not support Metal, which is needed to show the simulator.",
        pl: "Ten Mac nie obsługuje Metal, a bez tego nie można pokazać symulatora.",
    }
    device_no_touch => {
        en: "Clicks do not reach the simulator. Go back to the list and show it again.",
        pl: "Kliknięcia nie docierają do symulatora. Wróć do listy i pokaż go ponownie.",
    }
    device_no_keyboard => {
        en: "The keyboard does not work in this connection. Use the one on the device screen.",
        pl: "Klawiatura nie działa w tym połączeniu. Użyj klawiatury na ekranie urządzenia.",
    }
    device_no_rotation => {
        en: "This simulator cannot be rotated.",
        pl: "Tego symulatora nie można obrócić.",
    }
    xcode_needed => { en: "Xcode is needed", pl: "Potrzebny jest Xcode" }
    xcode_steps => {
        en: "iOS simulators come with Xcode; the command line tools are not enough. Install Xcode from the App Store, open it once and let it install the iOS platform. Then come back here.",
        pl: "Symulatory iOS są częścią Xcode, a same narzędzia wiersza poleceń nie wystarczą. Zainstaluj Xcode z App Store, otwórz go raz i pozwól zainstalować platformę iOS. Potem wróć tutaj.",
    }
    xcode_get => { en: "Open the App Store", pl: "Otwórz App Store" }
    no_simulators => { en: "No iPhone or iPad simulators", pl: "Brak symulatorów iPhone’a i iPada" }
    no_simulators_steps => {
        en: "In Xcode, open Settings → Components and install an iOS platform. Xcode adds the simulators by itself.",
        pl: "W Xcode otwórz Settings → Components i zainstaluj platformę iOS. Xcode sam doda symulatory.",
    }
    xcode_error => { en: "Xcode reported an error", pl: "Xcode zgłosił błąd" }
    files_mac => { en: "Files (⌘⇧E)", pl: "Pliki (⌘⇧E)" }
    files_ctrl => { en: "Files (Ctrl+Shift+E)", pl: "Pliki (Ctrl+Shift+E)" }
    add_to_queue => { en: "Add to queue", pl: "Dodaj do kolejki" }
    agent_mode => { en: "Agent mode", pl: "Tryb agenta" }
    choose_model => { en: "Choose a model", pl: "Wybierz model" }
    effort => { en: "Effort", pl: "Wysiłek" }
    changing => { en: "Changing…", pl: "Zmiana…" }
    between_turns => {
        en: "This setting can be changed between turns.",
        pl: "Ustawienie można zmienić między turami.",
    }
    agent_mode_hint => { en: "How the agent works", pl: "Tryb pracy agenta" }
    choose_provider_model => { en: "Choose a provider and model", pl: "Wybierz dostawcę i model" }
    effort_by_agent => {
        en: "The agent picks the reasoning effort and does not say which",
        pl: "Wysiłek rozumowania dobiera agent i nie podaje poziomu",
    }
    reasoning_effort => { en: "Reasoning effort", pl: "Wysiłek rozumowania" }
    loading_models(agent_name) => {
        en: "Loading models · {agent_name}…",
        pl: "Pobieranie modeli · {agent_name}…",
    }
    provider_unreachable(agent_name, error) => {
        en: "Could not connect to {agent_name}. Click the provider to try again. {error}",
        pl: "Nie udało się połączyć z {agent_name}. Kliknij dostawcę, żeby spróbować ponownie. {error}",
    }
    no_model_list(agent_name) => {
        en: "{agent_name} offers no list of models for this session.",
        pl: "{agent_name} nie udostępnia listy modeli dla tej sesji.",
    }
    loading_settings(agent_name) => {
        en: "Loading settings · {agent_name}…",
        pl: "Pobieranie ustawień · {agent_name}…",
    }
    model_starts_chat => {
        en: "Choosing a model starts a new chat in this project.",
        pl: "Wybór modelu rozpocznie nową rozmowę w tym projekcie.",
    }
    modes_hint => {
        en: "The modes of this agent. The agent still asks before using tools.",
        pl: "Tryby tego agenta. Zgody na narzędzia nadal pyta agent.",
    }
    no_models => { en: "No matching models.", pl: "Brak pasujących modeli." }
    fresh_session => {
        en: "New agent session: it does not know the earlier messages of this chat.",
        pl: "Nowa sesja agenta: nie zna wcześniejszych wiadomości z tej rozmowy.",
    }
    copy_code => { en: "Copy", pl: "Kopiuj" }
    copy_answer => { en: "Copy answer", pl: "Kopiuj odpowiedź" }
    jump_down => { en: "Jump to latest", pl: "Na dół" }
    provider_disabled(provider) => {
        en: "{provider} is turned off. The history of this chat stays, but you cannot send new messages until you turn it on.",
        pl: "{provider} jest wyłączony. Historia tej rozmowy zostaje, ale nowych wiadomości nie wyślesz, dopóki go nie włączysz.",
    }
    open_settings => { en: "Open settings", pl: "Otwórz ustawienia" }
    turns_missing => {
        en: "Some messages are missing from the database.",
        pl: "W bazie brakuje części wiadomości.",
    }
    read_again => { en: "Try again", pl: "Spróbuj ponownie" }
    loading_chat => { en: "Loading the chat…", pl: "Wczytywanie rozmowy…" }
    resuming_queue => { en: "Resuming the queue", pl: "Wznowienie kolejki" }
    next_message => { en: "The next message", pl: "Następna wiadomość" }
    starts_session(error, next) => {
        en: "{error} {next} will start a new agent session.",
        pl: "{error} {next} uruchomi nową sesję agenta.",
    }
    works_in_folder(folder) => {
        en: "The agent will work in the folder {folder}.",
        pl: "Agent będzie pracował w folderze {folder}.",
    }
    setup_intro => {
        en: "Choose a provider. You can review each file before anything downloads.",
        pl: "Wybierz dostawcę. Przed pobraniem możesz sprawdzić każdy plik.",
    }
    setup_write => { en: "Write a message", pl: "Napisz wiadomość" }
    setup_details => { en: "Technical details", pl: "Szczegóły techniczne" }
    setup_next => {
        en: "After installation, sign in with the provider’s tool. You won’t need to type any commands.",
        pl: "Po instalacji zalogujesz się w narzędziu dostawcy. Nie musisz wpisywać żadnych poleceń.",
    }
    pick_hint => {
        en: "Click the logo below the message to choose a provider and model.",
        pl: "Kliknij logo pod wiadomością, żeby wybrać dostawcę i model.",
    }
    welcome => { en: "Where do we start?", pl: "Od czego zaczynamy?" }

    // Ages and periods
    age_now => { en: "now", pl: "teraz" }
    age_years(years) => plural {
        en: ["{years} y", "{years} y"],
        pl: ["{years} r.", "{years} l.", "{years} l."],
    }
    period_hours(hours) => { en: "{hours} h", pl: "{hours} godz." }
    period_days(days) => plural {
        en: ["{days} day", "{days} days"],
        pl: ["{days} dzień", "{days} dni", "{days} dni"],
    }
    period_years(years) => { en: "{years} y", pl: "{years} r." }
    days_ago(days) => plural {
        en: ["{days} day ago", "{days} days ago"],
        pl: ["{days} dzień temu", "{days} dni temu", "{days} dni temu"],
    }
    checked_days(days) => plural {
        en: ["Checked {days} day ago", "Checked {days} days ago"],
        pl: ["Sprawdzono {days} dzień temu", "Sprawdzono {days} dni temu", "Sprawdzono {days} dni temu"],
    }
    mode_name => { en: "mode", pl: "tryb" }
    model_name => { en: "model", pl: "model" }
    theme_dark => { en: "Dark", pl: "Ciemny" }
    theme_light => { en: "Light", pl: "Jasny" }
    menu_new_chat => { en: "New Chat", pl: "Nowa rozmowa" }
    open_folder => { en: "Open folder…", pl: "Otwórz folder…" }
}
