# M0d na Windows: instalacja aktualizacji przez Velopack · 13 grudnia 2026

Próba lokalna na Windows 11 Pro 10.0.26300 (x64) dla rewizji `b0a1875` z niezacommitowanymi zmianami DSK-03d. Crate `velopack =1.2.161` i CLI `vpk 1.2.161` (narzędzie dotnet zainstalowane przez `dotnet tool install vpk --tool-path` w katalogu tymczasowym, .NET SDK 10.0.403). Bez uprawnień administratora i bez zmian w PATH.

## Przygotowanie

- Klucz testowy Ed25519 wygenerowany w katalogu tymczasowym. Po próbie usunięty (patrz „Sprzątanie”). W repozytorium `PRODUCTION_KEYS` pozostaje pusty.
- Dwie kopie drzewa poza repozytorium: N = `0.2.1` i N+1 = `0.2.2` (`version` w `Cargo.toml`, `cargo update --workspace --offline`). Zmiany w kopiach, które nie trafiają do repozytorium:
  - `PRODUCTION_KEYS` = klucz testowy, `RELEASES_URL` = `http://127.0.0.1:8765/releases/latest`, `allow_loopback_http: true`,
  - w `xtask release` wyłączony krok `cargo test` (testy uruchamiane osobno w repozytorium),
  - w `view.rs` dopisana linia ze znacznikiem w pasku bocznym (`.children(self.update_pill(cx))`),
  - w N i N+1 zmienna `BC_M0D_AUTORESTART=1` naciska „Uruchom ponownie teraz”, gdy aktualizacja jest gotowa (tylko na potrzeby próby restartu).
- Obie wersje zbudowane przez `cargo xtask release --velopack`. Powstały: `better-code-<wersja>-x86_64-pc-windows-msvc-full.nupkg` (19 MB), `better-code-x86_64-pc-windows-msvc-Setup.exe` (26 MB), `releases.x86_64-pc-windows-msvc.json`, archiwum ZIP i pliki `.sha256`.
- Manifest N+1 podpisany kluczem testowym: `BC_UPDATE_SIGNING_KEY=… cargo xtask update-manifest --tag v0.2.2 --dist dist`. Zawiera wpis `archive` dla ZIP i wpis `velopack` z `index` (indeks Velopacka) i `package` (nupkg).
- Lokalny serwer na `127.0.0.1:8765` (Python, tylko loopback) udawał API GitHub Releases: `/releases/latest` i `/download/<plik>` dla `update-v1.json`, `.sig`, indeksu i nupkg.
- Każdy przebieg miał osobny `BETTER_CODE_DATA_DIR` i `AGENTS_DIR` w katalogu tymczasowym. Instalacja: `Setup.exe --silent --installto <katalog tymczasowy>/install`.

## Przebieg i wyniki

| # | Krok | Wynik |
|---|---|---|
| 1 | Instalacja N przez `Setup.exe --silent --installto` | Działa. `install/` zawiera `Better Code.exe` (stub), `Update.exe`, `current/` (`sq.version` 0.2.1, kanał `x86_64-pc-windows-msvc`), `packages/`. Hook `--veloapp-install` przechodzi przez `VelopackApp::build().run()` i kończy proces przed GPUI. Instalator tworzy skrót w Menu Start i klucz deinstalacji w `HKCU`. |
| 2 | Start N, sprawdzenie po 15 s | N pobiera `releases/latest`, manifest, podpis, indeks i nupkg do `data/updates/v0.2.2/`, sprawdza podpis, indeks względem manifestu i pakiet względem indeksu, a potem przechodzi do stanu „gotowa”. |
| 3 | Zamknięcie okna (WM_CLOSE przez `taskkill` bez `/F`), pierwszy build | **Błąd znaleziony w próbie:** aktualizacja się nie zainstalowała. Zamknięcie ostatniego okna zwalnia encję `Workspace` razem z subskrypcją `on_app_quit`, zanim aplikacja zacznie wychodzić. Poprawka w `crates/bc-ui/src/updates.rs`: dodatkowo `cx.on_release(…)` dla `Workspace`. Ponowne wywołanie po `Started` nic nie robi. |
| 4 | Jak w 3, po poprawce | `Update.exe apply --waitPid <N> --silent --norestart -p …0.2.2…nupkg`. Po około 1 s `current/sq.version` = 0.2.2, w `packages/` jest tylko nupkg 0.2.2, skrót w Menu Start zaktualizowany. Ręczny start: uruchamia się 0.2.2 z oknem „Better Code”. |
| 5 | Restart: świeża instalacja N, `BC_M0D_AUTORESTART=1` | Po stanie „gotowa” N przekazuje pakiet (`Restart: true`) i wywołuje `cx.quit()`. Update.exe instaluje 0.2.2 i sam uruchamia nowy proces (inny PID, okno „Better Code”). |
| 6 | Zmieniony pakiet: świeża instalacja N, pobranie, potem zmiana jednego bajtu nupkg w `data/updates/v0.2.2/`, zamknięcie | Instalacja zablokowana. `sq.version` pozostaje 0.2.1, w `packages/` nie ma 0.2.2, w logu Velopacka nie ma nowego `Apply`. |
| 7 | Zmieniony indeks: ponowny start N z tym samym katalogiem danych (aplikacja pobiera pakiet ponownie i nie ufa staremu folderowi), potem zmiana `Size` w `releases.*.json`, zamknięcie | Instalacja zablokowana, jak w 6. |
| 8 | Deinstalacja `Update.exe uninstall --silent` | Usuwa katalog instalacji (z opóźnieniem 3 s przez `cmd /C … rmdir`), skrót w Menu Start, klucz `HKCU\…\Uninstall\better-code` i `%TEMP%\velopack_better-code`. Katalog danych z `BETTER_CODE_DATA_DIR` zostaje. |

Zmienione pliki po stronie serwera (inny indeks, inny pakiet, niepasujące nazwy, drugi wpis, nieznane i powtórzone pola) pokrywają testy automatyczne: `crates/bc-update/tests/velopack.rs`, `crates/bc-platform/src/updates/tests.rs`, `xtask/src/update.rs`.

## Zachowanie Velopacka ważne dla projektu

- **packId to `better-code`, nie `BetterCode`.** Velopack instaluje domyślnie do `%LocalAppData%\<packId>`, a deinstalacja usuwa cały ten katalog. Dane aplikacji leżą w `%LocalAppData%\BetterCode\data`, więc packId `BetterCode` przy deinstalacji skasowałby dane użytkownika. Test `the_install_folder_never_contains_the_data_folder` pilnuje tego warunku.
- **`--waitPid` zgłosił „Odmowa dostępu” w obu przekazaniach** (`Failed to wait for process … to exit … Continuing...`). W tej próbie aplikacja zdążyła wyjść i nic nie zostało zabite. Pierwotna interpretacja, że Update.exe w ogóle nie czekał, wymaga korekty. Ten sam komunikat może powstać po zakończeniu oczekiwania (DSK-03e poniżej).
- `download_updates` przy kopiowaniu do `install/packages` usuwa starsze nupkg. Po instalacji N+1 nie ma lokalnej kopii N do powrotu.
- Log Velopacka trafia do `%LocalAppData%\velopack\velopack_better-code.log`, poza katalog instalacji, i deinstalacja go nie usuwa.
- Velopack nie sprawdza, czy nowa wersja poprawnie wystartowała, i nie ma automatycznego powrotu.

## DSK-03e · przekazanie po zamknięciu bazy i sesji

### Skąd mogła się wziąć „Odmowa dostępu”

W Velopacku 1.2.161 `wait_exit_then_apply_updates` przekazuje `--waitPid` z PID-em bieżącego procesu Better Code. Uruchamia Update.exe przez `CreateProcessW` bez żądania podwyższonych uprawnień. W DSK-03d działo się to z obsługi restartu lub zamknięcia okna, jeszcze przed zwolnieniem sesji i zamknięciem SQLite.

W [kodzie oczekiwania Velopacka](https://docs.rs/crate/velopack/1.2.161/source/src/process_win.rs) ścieżka `wait_for_pid_to_exit` otwiera uchwyt z samym `PROCESS_SYNCHRONIZE`. Po udanym `WaitForSingleObject` próbuje odczytać kod wyjścia. [GetExitCodeProcess](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-getexitcodeprocess) wymaga dodatkowo `PROCESS_QUERY_INFORMATION` lub `PROCESS_QUERY_LIMITED_INFORMATION`. To wystarcza do wyjaśnienia błędu. Sam log M0d nie rozróżnia odmowy przy otwieraniu procesu od odmowy przy odczycie kodu wyjścia. Po błędzie lub upływie 60 s [instalator kontynuuje pracę](https://github.com/velopack/velopack/blob/1.2.161/src/bins/src/shared/util_common.rs), a podczas podmiany może wymusić zamknięcie procesów z katalogu instalacji.

### Nowa kolejność

1. GPUI sprawdza aktywne tury i prośby o zgodę. Przy restarcie i przy wyjściu tylko rezerwuje aktualizację. Zachowuje pierwszy wybór restartu. Silnik zapisuje końcową treść i status przed wysłaniem zdarzenia `Finished` do interfejsu.
2. Po powrocie z pętli GPUI na Windows `main` zamyka środowisko Tokio. Kończą się zadania sesji i sterowników ACP. Istniejący `ChildGuard` zleca zakończenie procesów agentów. Potwierdzenie zakończenia całego drzewa procesów wymaga próby na Windows.
3. `SqliteStore::close_for_update` wymaga wyłącznej własności bazy. Zamyka kolejkę, czeka na wątek zapisujący, sprawdza wynik operacji i `PRAGMA wal_checkpoint(TRUNCATE)`, po czym jawnie zamyka połączenie. Blokada `state.lock` trwa do przekazania paczki. Okno pracujące tylko w pamięci nie rozpoczyna aktualizacji.
4. Instalator ponownie weryfikuje manifest, indeks, paczkę oraz kopię w `packages`. Uruchamia bezpośrednio `Update.exe apply --wait` z tą kopią, katalogiem instalacji i katalogiem paczek. Zwykłe zamknięcie dodaje `--silent --norestart`. Proces aplikacji od razu wychodzi. [Tryb `--wait`](https://github.com/velopack/velopack/blob/1.2.161/src/bins/src/update.rs) sprawdza czas utworzenia rodzica i otwiera go z oboma potrzebnymi prawami. Jest to ukryta opcja CLI. Przy zmianie wersji `vpk` trzeba powtórzyć próbę i sprawdzić, czy można już wrócić do metody SDK.
5. Błąd zamknięcia bazy, weryfikacji lub uruchomienia instalatora ustawia `Failed` bez automatycznej ponownej próby w tym procesie. Aplikacja kończy się z błędem i próbuje zapisać pusty znacznik `data/update-failed`, żeby przy następnym starcie pokazać ostrzeżenie. Ten znacznik nie wykrywa awarii po uruchomieniu Update.exe.

### Weryfikacja

Na macOS test z atrapą instalatora sprawdza brak WAL i SHM, zachowanie blokady instancji, odczyt ostatniej odpowiedzi i jej statusu z kopii samego `state.db` oraz po ponownym otwarciu oryginału. Osobne testy obejmują zajętą bazę, błąd zapisu, czytelnika blokującego checkpoint, błąd przekazania i argumenty obu trybów instalacji.

**Próba DSK-03e na Windows pozostaje do wykonania.** Na zwykłym koncie bez podwyższenia uprawnień powtórzyć kroki 4 i 5 po zakończeniu ostatniej tury z lokalną atrapą ACP. Sprawdzić w N+1 jej pełną treść oraz status, brak działających adapterów przed podmianą i brak odmowy dostępu lub wymuszonego zamknięcia w logu. Powtórzyć kroki 6 i 7 i sprawdzić ostrzeżenie przy następnym starcie N.

Dla DSK-03f spójną kopię bazy i pakiet N trzeba zachować pod blokadą instancji po zamknięciu SQLite, przed `download_updates`. Katalog kopii i znacznik próby powinny leżeć poza `data/updates/` albo trzeba wyłączyć je ze sprzątania w `download::prepare`, które usuwa wpisy inne niż aktualny tag.

## Powrót po nieudanym starcie: projekt (niezaimplementowany)

Velopack tego nie zapewnia, więc zgodnie z poleceniem opisuję projekt:

1. Przed przekazaniem stara wersja zapisuje w `data/updates/attempt.json` wersje `z` i `do`, identyfikator próby i licznik startów = 0. Zachowuje też kopię nupkg N w `data/updates/rollback/` (Velopack swoją usuwa) i spójną kopię SQLite (`VACUUM INTO` albo backup API) po zatrzymaniu zapisów.
2. Nowa wersja zwiększa licznik na samym początku `main` (po `VelopackApp::run`). Potwierdza start dopiero po migracjach, otwarciu okna i pierwszym narysowaniu klatki, a wtedy usuwa `attempt.json`.
3. Jeśli przy starcie licznik ≥ 2 i wersja bieżąca = `do`, aplikacja nie otwiera okna. Odtwarza kopię SQLite, jeśli migracje zmieniły schemat, i instaluje zachowany pakiet N przez `UpdateManager` z `FileSource(rollback/)` i `AllowVersionDowngrade: true`, z tym samym sprawdzeniem podpisanego manifestu co przy aktualizacji. Wadliwą wersję wpisuje na listę `blocked`, którą koordynator pomija przy kolejnych sprawdzeniach.
4. Awaria przed punktem 2 (np. brak DLL) nie uruchamia kodu nowej wersji. Pomoże tu tylko zewnętrzny strażnik, czyli stub lub Update.exe. To trzeba zgłosić do Velopacka albo rozwiązać własnym, małym programem startowym.

## macOS i Linux

Wyłączone: `installation()` zwraca `archive`, a w `release.yml` kroki `vpk` są tylko dla Windows (TODO M0d dla macOS: `.app` z podpisem, notaryzacja i `vpk [osx] pack`; dla Linuksa: AppImage przez `vpk [linux] pack`). Na tych systemach aplikacja nadal pobiera i sprawdza archiwum, ale go nie instaluje, a przycisk ponownego uruchomienia się nie pokazuje.

## Czego nie sprawdzono

- Podpisu Authenticode `Setup.exe` i `Update.exe` oraz reakcji SmartScreen (pakiety próbne nie były podpisane).
- Delt (`--delta None`): aplikacja odrzuca indeksy z deltami i zawsze pobiera pełny pakiet.
- Aktualizacji w czasie trwającej tury lub otwartej prośby o zgodę na prawdziwym agencie. Odroczenie pokrywają testy jednostkowe (`active_turns_and_approvals_defer_installation_as_data`) i podgląd interfejsu, ale nie próba z agentem.
- Instalacji w domyślnym katalogu `%LocalAppData%\better-code` (próba używała `--installto`, żeby nie ruszać profilu).
- Wydania z GitHub Actions: workflow nie był uruchamiany.

## Sprzątanie

Wszystkie instalacje próbne odinstalowano przez `Update.exe uninstall --silent`. Po próbie sprawdzono, że nie ma skrótu w Menu Start, klucza `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\better-code`, katalogu `%LocalAppData%\better-code` ani `%TEMP%\velopack_better-code`. Katalog `%LocalAppData%\velopack` utworzyła ta próba (zawierał tylko log), więc go usunięto. Klucz testowy, serwer, kopie drzew, katalogi danych i narzędzie `vpk` z katalogu tymczasowego usunięto po próbie. Istniejących katalogów `%LocalAppData%\BetterCode` i `%LocalAppData%\bettercode-updater` nie ruszano.
