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

### Próba na Windows 14 grudnia 2026 r. · `4ea0e31`

Windows 11 Pro 10.0.26300 x64, Ryzen 7 9800X3D, GPUI Windows, zwykłe konto. Rust 1.100.1, Velopack i vpk 1.2.161, .NET SDK 10.0.403, Node.js 26.2.0. Dwie kopie z `git archive`, wersje 0.2.1 i 0.2.2, kanał `x86_64-pc-windows-msvc`, `cargo xtask release --velopack` z opt-level 0 i dwoma zadaniami kompilacji. Osobny identyfikator pakietu, `Setup.exe --silent --installto`, testowy podpis Ed25519 i serwer na 127.0.0.1. Każda próba miała własne katalogi danych i adapterów oraz atrapę ACP Kilo. Odczyt magazynu kluczy był wyłączony. W kopiach dodano sterowanie turami, restartem i odczytem historii oraz diagnostykę. Kod instalatora pozostał bez zmian.

| Przebieg | Wynik |
|---|---|
| Zamknięcie okna przez WM_CLOSE | Aktualizacja bez restartu. Ręcznie uruchomiona wersja 0.2.2 odczytała historię. |
| Opóźnienie wyjścia o 3 s | Update.exe czekał od 17:20:16 do 17:20:19. Po 1,3 s wciąż była zainstalowana wersja 0.2.1. Podmiana nastąpiła po zakończeniu rodzica z kodem 0. |
| Restart podczas drugiej tury | Odroczenie do końca tury, automatyczny start 0.2.2 i prawidłowa historia. |
| Zmiana bajtu nupkg | Instalacja zablokowana, kod 1, zachowana 0.2.1. Przy kolejnym starcie ostrzeżenie i usunięcie znacznika błędu. |
| Zmiana rozmiaru w indeksie | Tak samo jak dla zmienionej paczki. Brak nowego Apply w logu i brak pakietu 0.2.2 w instalacji. |

W pięciu przebiegach atrapa zakończyła się przed zamknięciem SQLite. Nie zostały WAL ani SHM. Kopia samego `state.db` zawierała ostatnią turę już przed przekazaniem. Po aktualizacji obie tury miały status `completed`, prawidłową treść i czas zakończenia. Ostatnia zachowała 1150 tokenów wejścia i 350 wyjścia. Schemat 12, `integrity_check` zwróciło `ok`, `foreign_key_check` bez naruszeń. W trzech udanych instalacjach log potwierdził `WaitParent` i PID rodzica. Nie było odmowy dostępu ani wymuszonego zakończenia. Na osobnej kopii bez zmian przeszło 9 testów DSK-03e.

Okna GPUI były ukryte. Ostrzeżenie sprawdzono w stanie okna. Próba nie objęła wieloprocesowych adapterów, kont, Authenticode ani SmartScreen. Usunięto pięć instalacji próbnych i ich skróty, wpisy, logi, narzędzia, klucz oraz katalogi tymczasowe.

## DSK-03f · powrót po nieudanym starcie

[Obsługa próby i powrotu](../../crates/bc-platform/src/updates/recovery.rs) działa w wydaniu Windows zainstalowanym przez Velopack. Katalog `data/recovery` leży poza katalogami sprzątanymi przez Velopack i pobieranie aktualizacji.

1. Przed pobraniem N+1 klient pobiera z wydania o tagu N jego podpisany manifest, indeks i pełny pakiet. Weryfikuje je tymi samymi kluczami i dla tej samej platformy co N+1. Wymaga dokładnie zainstalowanej wersji N. Brak podpisanej kopii N blokuje automatyczną instalację. Dotyczy to również wersji testowych bez manifestu.
2. Po zamknięciu SQLite, pod blokadą instancji, instalator sprawdza ponownie pakiet N, tworzy `snapshot.db`, porównuje SHA-256 kopii i oryginału, zapisuje atomowo `attempt.json` z identyfikatorem, wersjami, licznikiem i sumą bazy. Dopiero wtedy Velopack dostaje N+1.
3. Po uruchomieniu N+1 aplikacja przejmuje blokadę przed otwarciem bazy i zwiększa licznik. [SQLite](../../crates/bc-store/src/lib.rs) wykonuje migracje na osobnym pliku `update-trial.db`. Do potwierdzenia okna baza próbna pracuje w trybie `query_only`. Oryginał pozostaje zamknięty. Po pierwszej klatce program ponownie sprawdza sumę oryginału i brak dzienników, zaznacza podmianę, opróżnia WAL kopii, zamyka ją, atomowo przenosi na miejsce oryginału i wznawia zapis. Usuwa znacznik i kopię zapasową. Jeśli proces urwał się po podmianie, brak pliku próbnego przy ustawionym znaczniku podmiany pozwala dokończyć operację bez cofania danych.
4. Po dwóch niepotwierdzonych startach przy trzecim uruchomieniu N+1 sprawdza oryginał, kopię bazy, podpis i pliki N. Zapisuje blokadę wadliwej wersji i zleca Velopackowi powrót do N z lokalnego źródła z opcją `AllowVersionDowngrade`. Oryginalna baza jest nadal zgodna z N. N wyświetla ostrzeżenie o powrocie i pomija wadliwe wydanie. Jeśli oryginał się zmienił, program zachowuje oba stany do naprawy.

**Na MacBooku** testy z lokalnym serwerem HTTP, kluczem testowym i atrapą przekazania pakietu objęły dwa nieudane starty, wybór zweryfikowanego N bez sieci, blokadę N+1, podmianę pakietu, nowsze dane i przerwanie po zmianie nazwy bazy. Test SQLite objął blokadę drugiej instancji i zapis dopiero po potwierdzeniu.

W dodatkowej próbie GPUI na macOS 14 grudnia 2026 r. tymczasowy build kierował sztuczny znacznik do obsługi startu z pominięciem rozpoznania instalacji Windows. Obecność dzienników SQLite zatrzymała podmianę. Na zamkniętej bazie po otwarciu okna zniknął znacznik próby, wpis kontrolny pozostał, a `PRAGMA integrity_check` zwróciło `ok`. W wersji docelowej błąd sprawdzenia kopii otwiera okno z ostrzeżeniem i pamięcią tymczasową.

### Próba powrotu na Windows 14 grudnia 2026 r. · `64ff037`

PC właściciela z Windows 11, zwykłe konto. Próbę prowadził Gemini (Antigravity), bo Claude na PC nie był zalogowany, a Codex miał wyczerpany limit. Metoda jak w próbie DSK-03e: dwie kopie z `git archive` (0.2.1 i 0.2.2), `cargo xtask release --velopack` z `CARGO_BUILD_JOBS=2`, osobny identyfikator pakietu, testowy klucz Ed25519 tylko w kopiach, serwer na 127.0.0.1, atrapa ACP. Awarie 0.2.2 wywoływał przełącznik dodany tylko w kopii próbnej. Kod odzyskiwania pozostał bez zmian. Poprawki dotyczyły wyłącznie skryptu sterującego próbą (warunek końca tury, nazwa kolumny kosztu w zapytaniu kontrolnym).

| Przebieg | Wyjście z 0.2.1 | Awaria 0.2.2 | Wynik |
|---|---|---|---|
| run1 | z restartem | przed pierwszą klatką | Dwa starty z licznikiem 1 i 2, przy trzecim powrót do 0.2.1 przez Update.exe. Ostrzeżenie o powrocie i blokada 0.2.2 potwierdzone w logach. |
| run2 | bez restartu, start ręczny | przed pierwszą klatką | Jak run1. |
| run3 | z restartem | w trakcie migracji kopii bazy | Jak run1. |
| run4 | z restartem | po zaznaczeniu podmiany, przed nią | Jak run1. |
| run5 | z restartem | po podmianie bazy, przed usunięciem znacznika | Start dokończył podmianę bez cofania danych. |

Po każdym przebiegu baza: schemat 12, `integrity_check` = `ok`, brak naruszeń kluczy obcych, obie tury, ostatnia z 1150/350 tokenami i kosztem. Każda instalacja próbna została odinstalowana (`uninstall` z kodem 0), procesy serwera zakończone.

Raport nie jest pełny: limit Antigravity przerwał agenta przed opisem wersji narzędzi i przed usunięciem `%TEMP%\dsk03f-trial` (kopie drzew, paczki, testowy klucz, narzędzie vpk). Przy ponownym sprawdzeniu 14 grudnia potwierdzono, że katalog już nie istnieje. Pozostałości po przerwanej wcześniej próbie Codexa (`%TEMP%\bc03f8ab32c6`) usunięto. Nie ruszano `%LocalAppData%\BetterCode`, `bettercode-updater` ani zainstalowanej wersji 0.1.32.

**Do sprawdzenia na Windows** pozostaje rzeczywista podmiana przez Update.exe na zwykłym koncie, oba sposoby wyjścia, przerwanie migracji oraz dwie awarie przed pierwszą klatką. Po trzecim starcie sprawdzić wersję N, zachowanie ostatniej tury i brak ponownej propozycji N+1. Awaria przed wejściem do programu (np. brak wymaganej DLL) wymaga osobnego programu startowego. Obecny licznik nie wykrywa takiej awarii.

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
