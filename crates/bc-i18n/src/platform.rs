//! Texts of `bc-platform`.

messages! {
    invalid_entry => { en: "Choose a valid file or folder name.", pl: "Wpisz poprawną nazwę pliku lub folderu." }
    unsafe_entry => { en: "Cannot use a link or special file here.", pl: "Nie można tu użyć dowiązania ani pliku specjalnego." }


    // files/project.rs
    files_interrupted => {
        en: "Reading the files was interrupted.",
        pl: "Odczyt plików został przerwany.",
    }
    folder_not_opened(path) => {
        en: "Could not open the folder {path}.",
        pl: "Nie można otworzyć folderu {path}.",
    }
    folder_not_read(path) => {
        en: "Could not read the folder {path}.",
        pl: "Nie można odczytać folderu {path}.",
    }
    file_not_read(path) => {
        en: "Could not read the file {path}.",
        pl: "Nie można odczytać pliku {path}.",
    }
    file_not_saved(path) => {
        en: "Could not save the file {path}.",
        pl: "Nie można zapisać pliku {path}.",
    }

    // attachments.rs
    attachment_missing(name) => {
        en: "The file {name} does not exist or cannot be attached.",
        pl: "Plik {name} nie istnieje lub nie można go dołączyć.",
    }
    attachment_folder(name) => {
        en: "{name} is a folder. Attach the files you need from it.",
        pl: "{name} to folder. Dołącz z niego wybrane pliki.",
    }
    attachment_too_large(name, max) => {
        en: "{name} is larger than {max} GB.",
        pl: "{name} ma więcej niż {max} GB.",
    }
    image_too_large(name, max) => {
        en: "{name}: an image can have up to {max} MB.",
        pl: "{name}: obraz może mieć najwyżej {max} MB.",
    }
    image_not_supported => {
        en: "This image format is not supported. Use PNG, JPEG, GIF or WebP.",
        pl: "Ten format obrazu nie jest obsługiwany. Użyj PNG, JPEG, GIF lub WebP.",
    }
    image_not_saved(name) => {
        en: "Could not keep a copy of {name}.",
        pl: "Nie udało się zapisać kopii {name}.",
    }
    image_copy_lost(name) => {
        en: "The saved copy of {name} is missing or damaged. Attach it again.",
        pl: "Brakuje zapisanej kopii {name} lub jest uszkodzona. Dołącz ten obraz ponownie.",
    }
    pasted_text => { en: "Pasted text", pl: "Wklejony tekst" }
    text_not_saved => { en: "The text was not saved as a file.", pl: "Nie udało się zapisać tekstu jako pliku." }
    pasted_image => { en: "Pasted image", pl: "Wklejony obraz" }

    // git/mod.rs
    folder_missing(path) => {
        en: "The folder {path} does not exist.",
        pl: "Folder {path} nie istnieje.",
    }
    git_missing => { en: "Git was not found.", pl: "Nie znaleziono programu git." }
    git_not_started => { en: "Could not run git.", pl: "Nie udało się uruchomić git." }
    git_timeout => {
        en: "Git did not answer in time.",
        pl: "Git nie odpowiedział w wyznaczonym czasie.",
    }
    git_output => {
        en: "Could not read the output of git.",
        pl: "Nie udało się odczytać wyniku git.",
    }
    git_failed(message) => {
        en: "Git failed: {message}",
        pl: "Git zakończył się błędem: {message}",
    }
    git_no_repository => {
        en: "This folder isn’t in a Git repository.",
        pl: "Ten folder nie jest w repozytorium Git.",
    }
    git_nothing => {
        en: "There is nothing to commit.",
        pl: "Nie ma czego zatwierdzić.",
    }
    git_in_progress => {
        en: "A merge, rebase or similar operation isn’t finished. Finish or abort it in the terminal first.",
        pl: "Trwa scalanie, rebase albo podobna operacja. Najpierw dokończ ją lub przerwij w terminalu.",
    }
    git_no_author => {
        en: "Git doesn’t know your name and email. Set them in the terminal:\ngit config --global user.name \"Your Name\"\ngit config --global user.email \"you@example.com\"",
        pl: "Git nie zna Twojej nazwy i adresu e-mail. Ustaw je w terminalu:\ngit config --global user.name \"Imię Nazwisko\"\ngit config --global user.email \"ty@example.com\"",
    }
    git_commit_refused(message) => {
        en: "There is no commit. Git or a hook refused it:\n{message}",
        pl: "Commit nie powstał. Odrzucił go Git albo hook:\n{message}",
    }
    git_switch_changes(branch, files) => {
        en: "Switching to {branch} would overwrite your changes, so nothing was changed. Commit these files first:\n{files}",
        pl: "Przejście na {branch} nadpisałoby Twoje zmiany, więc nic się nie zmieniło. Najpierw zatwierdź te pliki:\n{files}",
    }
    git_switch_refused(message) => {
        en: "The branch was not changed:\n{message}",
        pl: "Nie udało się zmienić gałęzi:\n{message}",
    }
    git_branch_elsewhere(branch) => {
        en: "{branch} is open in another folder (worktree) of this repository.",
        pl: "{branch} jest otwarta w innym folderze (worktree) tego repozytorium.",
    }
    git_branch_exists(branch) => {
        en: "The branch {branch} already exists.",
        pl: "Gałąź {branch} już istnieje.",
    }
    git_branch_name(name) => {
        en: "“{name}” can’t be the name of a branch. Use letters, digits, - and /, without spaces.",
        pl: "„{name}” nie może być nazwą gałęzi. Użyj liter, cyfr, - i /, bez spacji.",
    }
    git_push_changed => {
        en: "The branch changed in the meantime. Check what you are pushing and try again.",
        pl: "Gałąź zmieniła się w międzyczasie. Sprawdź, co wypychasz, i spróbuj ponownie.",
    }
    git_push_behind(remote, branch) => {
        en: "{remote}/{branch} has commits that you don’t have. Nothing was pushed or overwritten. Pull them first.",
        pl: "{remote}/{branch} ma commity, których nie masz. Nic nie zostało wypchnięte ani nadpisane. Najpierw je pobierz.",
    }
    git_push_refused(message) => {
        en: "The push failed:\n{message}",
        pl: "Nie udało się wypchnąć zmian:\n{message}",
    }
    checkpoint_too_much => {
        en: "Too many files changed to record them. Something may be missing in .gitignore.",
        pl: "Zmieniło się zbyt wiele plików, aby je zapisać. Być może czegoś brakuje w .gitignore.",
    }
    checkpoint_missing => {
        en: "The state recorded for this turn is no longer in the repository.",
        pl: "Stanu zapisanego dla tej tury nie ma już w repozytorium.",
    }
    undo_changed => {
        en: "The files changed in the meantime. Nothing was undone. Check the list and try again.",
        pl: "Pliki zmieniły się w międzyczasie. Nic nie zostało cofnięte. Sprawdź listę i spróbuj ponownie.",
    }
    undo_interrupted => {
        en: "An earlier undo was interrupted. Finish it or put the files back first.",
        pl: "Wcześniejsze cofanie zostało przerwane. Najpierw je dokończ albo przywróć pliki.",
    }
    undo_link(path) => {
        en: "{path} is a link to another folder. Nothing was changed.",
        pl: "{path} to łącze do innego folderu. Nic nie zostało zmienione.",
    }
    git_format => {
        en: "Unknown format of the git status output.",
        pl: "Nieznany format wyniku git status.",
    }

    // lib.rs
    no_config_folder => {
        en: "There is no configuration folder.",
        pl: "Brak katalogu konfiguracji.",
    }
    no_user_data_folder => {
        en: "There is no folder for user data.",
        pl: "Brak katalogu danych użytkownika.",
    }
    project_missing(path) => {
        en: "The project folder {path} does not exist.",
        pl: "Folder projektu {path} nie istnieje.",
    }
    folder_not_created(path) => {
        en: "Could not create the folder {path}.",
        pl: "Nie można utworzyć katalogu {path}.",
    }
    adapter_missing(name) => {
        en: "The {name} adapter is missing. Open Settings → Providers and install it.",
        pl: "Brak adaptera {name}. Otwórz Ustawienia → Dostawcy i zainstaluj adapter.",
    }
    adapter_for_key => {
        en: "To use an API key, install the supported adapter version in Settings → Providers.",
        pl: "Aby użyć klucza API, zainstaluj obsługiwaną wersję adaptera w Ustawieniach → Dostawcy.",
    }
    no_stdin => { en: "stdin is missing", pl: "Brak stdin" }
    no_stdout => { en: "stdout is missing", pl: "Brak stdout" }
    no_stderr => { en: "stderr is missing", pl: "Brak stderr" }

    // providers.rs
    node_too_old(node, version) => {
        en: "Codex needs Node.js {node} or newer, but this computer has {version}. Install a newer version from nodejs.org.",
        pl: "Codex potrzebuje Node.js {node} lub nowszego, a na tym komputerze jest {version}. Zainstaluj nowszą wersję z nodejs.org.",
    }
    node_missing(node) => {
        en: "Codex needs Node.js {node} or newer, and it is not on this computer. Install it from nodejs.org.",
        pl: "Codex potrzebuje Node.js {node} lub nowszego, a nie ma go na tym komputerze. Zainstaluj go z nodejs.org.",
    }
    no_status_command => {
        en: "The installed adapter has no sign-in status command.",
        pl: "Brak polecenia stanu logowania w instalacji adaptera.",
    }
    sign_in_unchecked(error) => {
        en: "Could not check the sign-in: {error}.",
        pl: "Nie udało się sprawdzić logowania: {error}.",
    }
    status_timeout => {
        en: "The sign-in status command did not answer within 20 s.",
        pl: "Polecenie stanu logowania nie odpowiedziało w ciągu 20 s.",
    }
    no_pinned_versions_for(name) => {
        en: "There are no pinned versions of the {name} adapter.",
        pl: "Brak przypiętych wersji adaptera {name}.",
    }
    npm_missing(node) => {
        en: "npm was not found. Install Node.js {node}+ from nodejs.org (it includes npm).",
        pl: "Nie znaleziono npm. Zainstaluj Node.js {node}+ z nodejs.org (npm jest w zestawie).",
    }
    no_pinned_versions => {
        en: "There are no pinned versions of the adapter.",
        pl: "Brak przypiętych wersji adaptera.",
    }
    no_install_folder => {
        en: "There is no installation folder.",
        pl: "Brak katalogu instalacji.",
    }
    invalid_plan => { en: "Invalid installation plan.", pl: "Nieprawidłowy plan instalacji." }
    adapter_file_missing(path) => {
        en: "npm finished, but the adapter file {path} is missing.",
        pl: "npm zakończył pracę, ale brakuje pliku adaptera {path}.",
    }
    staging_not_removed(path) => {
        en: "Could not remove the previous installation attempt {path}.",
        pl: "Nie można usunąć poprzedniej próby instalacji {path}.",
    }
    not_removed(path) => { en: "Could not remove {path}.", pl: "Nie można usunąć {path}." }
    not_replaced(path) => {
        en: "Could not replace {path}. Close the chats with this provider and try again.",
        pl: "Nie można zastąpić {path}. Zamknij rozmowy z tym dostawcą i spróbuj ponownie.",
    }
    not_moved(path) => {
        en: "Could not move the installation to {path}.",
        pl: "Nie można przenieść instalacji do {path}.",
    }
    npm_not_started(node) => {
        en: "Could not run npm. Install Node.js {node}+ from nodejs.org.",
        pl: "Nie udało się uruchomić npm. Zainstaluj Node.js {node}+ z nodejs.org.",
    }
    install_running => {
        en: "This provider is already being installed in another window of Better Code.",
        pl: "Ten dostawca jest już instalowany w innym oknie Better Code.",
    }
    no_disk_space => {
        en: "There is not enough disk space. Free about 1 GB and try again.",
        pl: "Brakuje miejsca na dysku. Zwolnij około 1 GB i spróbuj ponownie.",
    }

    // native.rs
    program_not_downloaded(name, reason) => {
        en: "Could not download {name}: {reason}. Check the internet connection and try again. The download continues where it stopped.",
        pl: "Nie udało się pobrać pliku {name}: {reason}. Sprawdź internet i spróbuj ponownie. Pobieranie ruszy od miejsca, w którym się zatrzymało.",
    }
    program_not_saved(name, reason) => {
        en: "Could not save {name} on the disk: {reason}.",
        pl: "Nie udało się zapisać pliku {name} na dysku: {reason}.",
    }
    program_rejected(name) => {
        en: "{name} is not the file the publisher released: its checksum is different. It was deleted and nothing was installed. Try again.",
        pl: "{name} to nie jest plik wydany przez twórcę: ma inną sumę kontrolną. Został usunięty i nic nie zainstalowano. Spróbuj ponownie.",
    }
    program_not_unpacked => {
        en: "Could not unpack the downloaded program.",
        pl: "Nie udało się rozpakować pobranego programu.",
    }
    program_unsafe(name) => {
        en: "The downloaded archive has an unexpected entry, {name}. Nothing was installed.",
        pl: "Pobrane archiwum zawiera nieoczekiwany wpis {name}. Nic nie zainstalowano.",
    }
    program_incomplete(archive, name) => {
        en: "{archive} does not contain {name}. Nothing was installed.",
        pl: "W archiwum {archive} brakuje pliku {name}. Nic nie zainstalowano.",
    }
    install_cancelled => { en: "Installation cancelled.", pl: "Anulowano instalację." }
    npm_offline => {
        en: "No connection to the npm registry (registry.npmjs.org). Check the internet connection or proxy and try again.",
        pl: "Brak połączenia z rejestrem npm (registry.npmjs.org). Sprawdź internet lub proxy i spróbuj ponownie.",
    }
    npm_failed(status) => {
        en: "npm ci failed ({status}). The installation log has the details.",
        pl: "npm ci zakończył się błędem ({status}). Szczegóły są w dzienniku instalacji.",
    }
    temp_path_unsupported => {
        en: "Unsupported path of the temporary folder.",
        pl: "Nieobsługiwana ścieżka katalogu tymczasowego.",
    }
    terminal_window_failed => {
        en: "Could not open a terminal window.",
        pl: "Nie udało się otworzyć okna terminala.",
    }
    terminal_app_failed => {
        en: "Could not open the Terminal application.",
        pl: "Nie udało się otworzyć aplikacji Terminal.",
    }
    unsafe_for_cmd => {
        en: "This command cannot be run safely in a cmd window. Run it yourself.",
        pl: "Tego polecenia nie można bezpiecznie uruchomić w oknie cmd. Uruchom je samodzielnie.",
    }
    invalid_variable => {
        en: "Invalid name of an environment variable.",
        pl: "Nieprawidłowa nazwa zmiennej środowiskowej.",
    }

    // lsp
    server_unknown(id) => {
        en: "There is no language server {id} for this computer.",
        pl: "Na ten komputer nie ma serwera języka {id}.",
    }
    server_missing(name) => {
        en: "The language server for {name} is not installed.",
        pl: "Serwer języka dla {name} nie jest zainstalowany.",
    }
    server_not_started(name) => {
        en: "Could not start the language server for {name}.",
        pl: "Nie udało się uruchomić serwera języka dla {name}.",
    }
    server_ended(name) => {
        en: "The language server for {name} ended unexpectedly.",
        pl: "Serwer języka dla {name} niespodziewanie zakończył pracę.",
    }
    server_hangs(name) => {
        en: "The language server for {name} does not respond.",
        pl: "Serwer języka dla {name} nie odpowiada.",
    }
    server_refused(name) => {
        en: "The language server for {name} did not accept the project.",
        pl: "Serwer języka dla {name} nie przyjął projektu.",
    }

    // secrets/mod.rs
    kilo_key_only => {
        en: "Enter the Kilo API key without a server address.",
        pl: "Podaj klucz API Kilo bez adresu serwera.",
    }
    adapter_not_started => {
        en: "Could not start the ACP adapter.",
        pl: "Nie udało się uruchomić adaptera ACP.",
    }

    // updates/client.rs
    invalid_address => { en: "invalid address", pl: "nieprawidłowy adres" }
    https_required => {
        en: "the update address must use HTTPS",
        pl: "adres aktualizacji musi używać HTTPS",
    }
    invalid_request => { en: "invalid request", pl: "nieprawidłowe zapytanie" }
    response_timeout => { en: "the response timed out", pl: "przekroczono czas odpowiedzi" }
    too_many_redirects => { en: "too many redirects", pl: "zbyt wiele przekierowań" }
    no_connection => { en: "no connection to the server", pl: "brak połączenia z serwerem" }
    connection_broken => { en: "the connection was interrupted", pl: "połączenie przerwane" }
    invalid_redirect => { en: "invalid redirect", pl: "nieprawidłowe przekierowanie" }
    response_too_large => { en: "the response is too large", pl: "odpowiedź jest za duża" }
    download_stalled => { en: "the download stalled", pl: "pobieranie wstrzymane" }

    // updates/download.rs
    no_installer_index => { en: "the installer index is missing", pl: "brak indeksu instalatora" }
    verification_interrupted => {
        en: "the verification was interrupted",
        pl: "weryfikacja przerwana",
    }
    invalid_range => { en: "invalid range", pl: "nieprawidłowy zakres" }
    other_range => {
        en: "the server returned a different range",
        pl: "serwer zwrócił inny zakres",
    }
    cannot_resume => { en: "the download cannot be resumed", pl: "nie można wznowić pobierania" }
    package_too_large => {
        en: "the package is larger than the manifest says",
        pl: "paczka jest większa niż w manifeście",
    }
    incomplete_download => { en: "incomplete download", pl: "pobieranie niepełne" }

    // updates/installer.rs
    no_update_file => { en: "the update file is missing", pl: "brak pliku aktualizacji" }
    update_file_too_large => {
        en: "the update file is too large",
        pl: "plik aktualizacji jest za duży",
    }
    no_update_folder => { en: "the update folder is missing", pl: "brak katalogu aktualizacji" }
    update_folder_not_regular => {
        en: "the update folder is not a regular folder",
        pl: "katalog aktualizacji nie jest zwykłym katalogiem",
    }
    update_folder_shared => {
        en: "other users can access the update folder",
        pl: "katalog aktualizacji jest dostępny dla innych",
    }
    package_outside => {
        en: "the package is outside the update folder",
        pl: "paczka leży poza katalogiem aktualizacji",
    }
    version_mismatch => {
        en: "the version differs from the downloaded one",
        pl: "wersja nie zgadza się z pobraną",
    }
    package_mismatch => {
        en: "the package does not match the manifest",
        pl: "paczka nie zgadza się z manifestem",
    }
    installation_without_index => {
        en: "this installation has no installer index",
        pl: "ta instalacja nie ma indeksu instalatora",
    }
    channel_mismatch => {
        en: "the installer channel does not fit this platform",
        pl: "kanał instalatora nie pasuje do platformy",
    }
    no_package => { en: "the package is missing", pl: "brak paczki" }
    package_not_regular => {
        en: "the package is not a regular file",
        pl: "paczka nie jest zwykłym plikiem",
    }
    installer_rejected => {
        en: "the installer rejected the package",
        pl: "instalator odrzucił paczkę",
    }
    installer_error(other) => { en: "installer: {other}", pl: "instalator: {other}" }
    no_installer_config => {
        en: "the installer configuration is missing",
        pl: "brak konfiguracji instalatora",
    }
    installation_changed => {
        en: "the installed application has changed",
        pl: "zmieniła się instalacja programu",
    }
    installer_blind => {
        en: "the installer does not see the verified version",
        pl: "instalator nie widzi zweryfikowanej wersji",
    }
    installer_other_package => {
        en: "the installer chose a different package",
        pl: "instalator wybrał inną paczkę",
    }

    // updates/installer/unix.rs
    no_velopack => {
        en: "there is no matching Velopack installation",
        pl: "brak zgodnej instalacji Velopack",
    }

    // updates/launch.rs
    invalid_launcher => {
        en: "Invalid name of the launcher.",
        pl: "Nieprawidłowa nazwa programu startowego.",
    }
    app_failed(status) => {
        en: "The application failed ({status}).",
        pl: "Aplikacja zakończyła się błędem ({status}).",
    }

    // updates/mod.rs
    no_system_certificates => {
        en: "system certificates are missing",
        pl: "brak certyfikatów systemowych",
    }
    invalid_github_response => {
        en: "invalid response from GitHub",
        pl: "nieprawidłowa odpowiedź GitHuba",
    }
    index_mismatch => {
        en: "the index does not match the manifest",
        pl: "indeks nie zgadza się z manifestem",
    }

    // updates/recovery.rs
    invalid_database => { en: "Invalid database file.", pl: "Nieprawidłowy plik bazy." }
    database_has_wal => {
        en: "The database has a journal. Both versions were kept for repair.",
        pl: "Baza zawiera dziennik. Zachowano obie wersje do naprawy.",
    }
    database_changed => {
        en: "The database changed after the update started. Both versions were kept for repair.",
        pl: "Baza zmieniła się po rozpoczęciu aktualizacji. Zachowano obie wersje do naprawy.",
    }
    no_database_hash => { en: "The checksum of the database is missing.", pl: "Brak sumy bazy." }
    no_trial_database => { en: "The trial database is missing.", pl: "Brak próbnej bazy." }
    recovery_folder_failed => {
        en: "The recovery folder could not be prepared.",
        pl: "Nie można przygotować katalogu odzyskiwania.",
    }
    no_signed_copy => {
        en: "There is no signed copy of the current version to recover from.",
        pl: "Brak podpisanej kopii bieżącej wersji do odzyskiwania.",
    }
    no_data_folder => { en: "There is no data folder.", pl: "Brak katalogu danych." }
    no_previous_copy => {
        en: "There is no copy of the previous version.",
        pl: "Brak kopii poprzedniej wersji.",
    }
    update_running => {
        en: "The previous update is still running.",
        pl: "Trwa poprzednia aktualizacja.",
    }
    release_blocked => { en: "A faulty release was blocked.", pl: "Zablokowano wadliwe wydanie." }
    copy_unconfirmed => {
        en: "The copy of the database could not be confirmed.",
        pl: "Nie udało się potwierdzić kopii bazy.",
    }
    failed_again(version) => {
        en: "Version {version} failed to start again. The next start of Better Code will restore the previous version.",
        pl: "Wersja {version} znowu się nie uruchomiła. Następne uruchomienie Better Code przywróci poprzednią wersję.",
    }
    failed_once(version) => {
        en: "Version {version} failed to start. Start Better Code again.",
        pl: "Wersja {version} nie uruchomiła się. Uruchom Better Code ponownie.",
    }
    finish_update => {
        en: "Finish the update in the installed version of Better Code.",
        pl: "Dokończ aktualizację w zainstalowanej wersji Better Code.",
    }
    invalid_recovery_folder => {
        en: "The recovery folder is invalid.",
        pl: "Katalog odzyskiwania jest nieprawidłowy.",
    }
    invalid_marker => { en: "Invalid update marker.", pl: "Nieprawidłowy znacznik aktualizacji." }
    invalid_direction => {
        en: "Invalid direction of the update.",
        pl: "Nieprawidłowy kierunek aktualizacji.",
    }
    no_trial_phase => { en: "The phase of the trial is missing.", pl: "Brak fazy próby." }
    swap_needs_repair => {
        en: "The replacement of the database needs repair.",
        pl: "Podmiana bazy wymaga naprawy.",
    }
    rolled_back(to, from) => {
        en: "Version {to} failed to start. Version {from} was restored and the faulty update was blocked.",
        pl: "Wersja {to} nie uruchomiła się. Przywrócono {from} i zablokowano wadliwą aktualizację.",
    }
    version_not_installed(to) => {
        en: "Version {to} could not be installed.",
        pl: "Nie udało się zainstalować wersji {to}.",
    }
    other_version => {
        en: "The update attempt concerns a different version.",
        pl: "Próba aktualizacji dotyczy innej wersji.",
    }
    no_attempt_count => { en: "The attempt counter is missing.", pl: "Brak licznika prób." }
    damaged_copy => { en: "The copy of the database is damaged.", pl: "Uszkodzona kopia bazy." }

    // files/mod.rs
    root_not_absolute => {
        en: "the workspace root must be absolute",
        pl: "folder projektu musi mieć pełną ścieżkę",
    }
    foreign_revision => {
        en: "the revision belongs to another document",
        pl: "rewizja dotyczy innego dokumentu",
    }
    changed_while_read => {
        en: "the document changed while it was being read",
        pl: "dokument zmienił się w trakcie odczytu",
    }
    document_too_large => {
        en: "a file can have up to 2 MB",
        pl: "plik może mieć najwyżej 2 MB",
    }
    no_reparse_points => {
        en: "workspace paths cannot use reparse points",
        pl: "ścieżki w projekcie nie mogą prowadzić przez dowiązania",
    }
    relative_path_expected => {
        en: "expected a valid workspace-relative path without parent components",
        pl: "oczekiwano poprawnej ścieżki względem projektu, bez folderów nadrzędnych",
    }
    regular_file_expected => {
        en: "the path must name a regular file",
        pl: "ścieżka musi wskazywać zwykły plik",
    }

    // desktop_shortcut.rs
    no_start_menu_shortcut => {
        en: "The Better Code shortcut is missing in the Start menu, and the one on the desktop is its copy. Run the installer again to restore it.",
        pl: "W menu Start nie ma skrótu Better Code, a skrót na pulpicie jest jego kopią. Uruchom instalator ponownie, żeby go przywrócić.",
    }
    desktop_name_taken(name) => {
        en: "The desktop already has another file named {name}.",
        pl: "Na pulpicie jest już inny plik o nazwie {name}.",
    }
    not_our_shortcut => {
        en: "the file is not a Better Code shortcut",
        pl: "plik nie jest skrótem Better Code",
    }

    // terminal.rs
    shell_not_started(shell, error) => {
        en: "{shell} could not be started: {error}",
        pl: "Nie udało się uruchomić {shell}: {error}",
    }

    // devices.rs
    xcode_missing => { en: "Xcode is not installed.", pl: "Xcode nie jest zainstalowany." }
    device_unknown => { en: "Xcode does not know this simulator.", pl: "Xcode nie zna tego symulatora." }
    simctl_timeout => {
        en: "Xcode did not answer in time.",
        pl: "Xcode nie odpowiedział na czas.",
    }
    screenshot_failed => {
        en: "Xcode did not return a screenshot.",
        pl: "Xcode nie zwrócił zrzutu ekranu.",
    }
}
