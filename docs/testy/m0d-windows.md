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
- **`--waitPid` zgłosił „Odmowa dostępu” w obu przekazaniach** (`Failed to wait for process … to exit … Continuing...`). Update.exe nie czekał więc na proces, tylko od razu sprawdził procesy uruchomione z katalogu instalacji. Velopack zamyka je siłą, a pomija tylko siebie. W tej próbie aplikacja zdążyła już wyjść i nic nie zostało zabite. Przyczyny nie wyjaśniono: może to wynikać z uprawnień środowiska, w którym uruchomiono próbę. Ryzyko: jeśli aplikacja jeszcze zapisuje SQLite, Update.exe może ją zabić. SQLite przetrwa to bez uszkodzenia, ale ostatnie zapisy mogą przepaść. Zalecenie przed włączeniem M0d: przekazywać aktualizację dopiero po zamknięciu bazy i procesów agentów i powtórzyć próbę na zwykłym koncie bez sandboxa.
- `download_updates` przy kopiowaniu do `install/packages` usuwa starsze nupkg. Po instalacji N+1 nie ma lokalnej kopii N do powrotu.
- Log Velopacka trafia do `%LocalAppData%\velopack\velopack_better-code.log`, poza katalog instalacji, i deinstalacja go nie usuwa.
- Velopack nie sprawdza, czy nowa wersja poprawnie wystartowała, i nie ma automatycznego powrotu.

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
