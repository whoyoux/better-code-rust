# Better Code Rust · stan prac

Stan kodu po `a8a1391`, 13 grudnia 2026 r. Identyfikatory funkcji, granice pakietów i kryteria odbioru opisuje [plan](T3-FUNKCJE-I-ARCHITEKTURA-RUST.md#plan). Wersja testowa `v0.2.1` (13 grudnia 2026 r.) obejmuje wszystko do poprawek po próbie na Macu; `v0.2.0` kończy się na czcionkach jak w T3 Code, a `v0.1.0` odpowiada `a7f2e2c`.

**Przekazanie pracy.** Cykl pracy koordynatora i subagentów opisuje [proces pracy](PROCES-PRACY.md). Zacznij od [zadań do przekazania](#zadania-do-przekazania-równolegle). Sprawdź najnowszy stan `main` i otwarte zmiany w swoim zakresie. Opisy pomiarów poniżej dotyczą wskazanych rewizji.

**Decyzja o Claude, 13 grudnia 2026 r.** Utrzymujemy logowanie jak w T3 Code. Better Code wyświetla metody adaptera ACP, a oficjalne narzędzie CLI obsługuje logowanie w terminalu. Nie pobieramy tokenów subskrypcji. Osobnym, wolnym zadaniem jest obsługa kluczy API podanych przez użytkownika (PRV-07).

## Stan etapów

| Etap | Co działa i gdzie to znaleźć | Co pozostaje do sprawdzenia lub wdrożenia |
|---|---|---|
| M0a · częściowy odbiór | Cykl tury `449949e`, okno GPUI i trzy profile ACP `946c7d7`. Na Windows potwierdzono odpowiedź oraz Stop dla każdego agenta. | Na macOS arm64 potwierdzono okno. Pozostają odpowiedź i Stop na Macu oraz pełny test na Linuksie X11 i Wayland. [Wyniki i kryteria](T3-FUNKCJE-I-ARCHITEKTURA-RUST.md#testy). |
| M0b · w toku | Zgody `58387d2`, historia SQLite i obsługa przerwania `f6396ed`, projekty i wznowienie `d64263e`. | Powtórzyć wznowienie Codex na żywo. Sprawdzić zamknięcie aplikacji podczas oczekiwania na zgodę oraz odtworzenie wątku po restarcie na każdym systemie. |
| Opcje sesji · Windows i część prób macOS | Tryb `4a014d1`, model i rozumowanie `795bb5d`, katalog ACP przed pierwszym promptem `96f6e0c`. Od `c624518` jeden przycisk otwiera menu dostawców i modeli. Ostatni wybór dla nowych rozmów zapisuje się niezależnie od historii. | Na macOS sprawdzić Codex po zalogowaniu oraz interakcję myszą i klawiaturą. Na Linuksie powtórzyć całą próbę. AGT-07 obejmuje również własny katalog modeli, który pozostaje do wdrożenia. |
| Interfejs · wdrożone elementy | Motywy jasny i ciemny `ffb731c`, ikony agentów i projektów `16e61e5`, logo modeli i zwijanie projektów `913dc4c`, ikony aplikacji `e0dd0fe`. Pasek tytułu używa [produkcyjnego znaku B3](../crates/bc-ui/src/logos/SOURCES.md) od `8561ffe`. Na Windows potwierdzono go w obu motywach i ponownie uruchomiono 48 testów, Clippy i kontrolę formatowania. | Zwijanie grup działa w obrębie uruchomienia. Na macOS sprawdzono B3 w oknie i Docku. Natywne ikony do sprawdzenia na X11, integracja z pulpitem Wayland do uzupełnienia. |
| M0c · otwarte | Aplikacja zna katalog projektu. PoC zawiera przykłady edytora i drzewa plików. | Przenieść edytor, drzewo, status Git, stronicowanie oraz motywy JSON. Zadania poniżej. |
| M0d · częściowo wdrożone | Publikacja z tagu `a7f2e2c`. Od `f393242` [xtask](../xtask/src/main.rs) obsługuje paczki, testy, podpis macOS, notaryzację i instalację adapterów z CLI. Ekran Dostawcy korzysta z tej samej logiki instalacji. | DSK-03 wymaga podpisanego manifestu aktualizacji, weryfikacji, instalacji po zamknięciu i próby powrotu do wcześniejszej wersji. |
| PRV-01 · ekran Dostawcy (Windows) | `5cf5157`: [`bc-ui/src/settings.rs`](../crates/bc-ui/src/settings.rs). Ustawienia zastępują panel rozmowy (pasek boczny, Ctrl+, / ⌘,), na razie jedna strona, „Dostawcy”, w układzie T3: lista z logo, wersją, stanem i przełącznikiem, szczegóły ze stanem, „Sprawdź ponownie” (głęboko) i czasem kontroli, instalacja po potwierdzeniu z dokładnym poleceniem, folderem i warunkami dostawcy, dziennik npm z Anuluj, logowanie każdą ogłoszoną metodą (polecenie terminala widoczne przed startem), wylogowanie z potwierdzeniem. Klucze API oznaczone „wkrótce” (PRV-07). Etykieta „Claude” w całym UI, `Profile.name` bez zmian ([`identity.rs`](../crates/bc-ui/src/identity.rs) `agent_label`). Wyłączony dostawca znika z menu w composerze i z domyślnych nowych rozmów, rozmowa z nim pokazuje komunikat z przyciskiem do Ustawień. Zrzuty `620e92d`: `BC_UI_SETTINGS=1` (stałe stany, `BC_UI_PROVIDER`, `BC_UI_STEP=log\|login\|logout\|note`, `BC_UI_DISABLED`), `BC_UI_SETTINGS=live` (prawdziwa kontrola pasywna; na Windows 11 wszyscy trzej „Gotowy”). | Instalacji, logowania i wylogowania z ekranu nie wykonano na prawdziwym katalogu ani kontach. Próba na macOS i Linuksie. Kolejne strony Ustawień (SET-04) dodaje się w `settings::Page`. |
| PRV-02…06 · warstwa bez UI | API w [`bc-engine/src/providers.rs`](../crates/bc-engine/src/providers.rs) (opis na początku pliku): włączanie dostawców (SQLite, schemat 7), stan z Node.js, wersją z `package.json`, poleceniem stanu dostawcy i ACP `initialize` (głęboko: `session/new`), instalacja `npm ci --ignore-scripts` do `agents/v2/<dostawca>` z wycofaniem do `agents/v1`, logowanie w terminalu systemowym lub przez ACP `authenticate`, wylogowanie przez ACP `logout` albo CLI. Sonda: `acp_probe -- all --providers`. | Ekran PRV-01 gotowy (wiersz wyżej). Terminal sprawdzony tylko na Windows; macOS (Terminal.app) i Linux (lista emulatorów) do próby. Logowania i wylogowania nie wykonano na prawdziwych kontach. |
| M1–M4 · plan | Część funkcji P0 działa w etapach M0. | Do odbioru M1 pozostają m.in. próby instalacji i logowania z UI na każdym systemie, klucze API (PRV-07), kolejka, załączniki, personalizacja i aktualizacje. Pozostałe warunki określają §9–10 planu. |

## Zadania do przekazania równolegle

Każdy wiersz stanowi niezależny zakres pierwszej zmiany. Przy przejęciu wpisz właściciela, gałąź i stan zadania. Przy oddaniu dopisz rewizję, wynik sprawdzenia i ewentualne blokady. Wspólne punkty integracji opisano pod tabelą.

| Zadanie | Zakres pierwszej zmiany | Warunek odbioru | Stan | Właściciel i gałąź |
|---|---|---|---|---|
| PRV-07 · własne klucze API | `crates/bc-platform/src/secrets/`. Odczyt, zapis i usuwanie klucza przekazanego przez użytkownika w magazynie systemowym. Uzgodnić interfejs z `bc-engine` przed podpięciem UI. | Testy na danych fikcyjnych obejmują rozdzielenie dostawców, brak magazynu oraz brak sekretu w logach i błędach. | Gotowe `a32af5e`: [`bc-platform/src/secrets`](../crates/bc-platform/src/secrets/mod.rs), interfejs `SecretStore` w [`bc-engine/src/secrets.rs`](../crates/bc-engine/src/secrets.rs). Brak UI i przekazania klucza do adaptera. | Astra / secrets · `main` |
| DSK-03 · manifest aktualizacji | Walidacja formatu i podpisu manifestu z §6.14 na lokalnych próbkach i testowych kluczach. | Poprawny manifest przechodzi. Zmienione bajty, niewłaściwy klucz lub niewłaściwa platforma blokują instalację. | Gotowe `a32af5e`: [`crates/bc-update`](../crates/bc-update/src/lib.rs), weryfikacja offline. Brak pobierania, instalacji i publikacji manifestu w wydaniu. | Astra / manifest · `main` |
| GIT-01 · status Git | `crates/bc-platform/src/git/`. Odczyt i parser `git status --porcelain=v2 -z --branch`, wynik dla wskazanego katalogu. | Testy w repozytorium tymczasowym obejmują nowy plik, zmiany w indeksie i poza nim, zmianę nazwy, spacje i Unicode oraz katalog poza repozytorium. | Gotowe `a32af5e`: [`bc-platform/src/git`](../crates/bc-platform/src/git/mod.rs), `status(dir)`. Brak UI. | Sonnet / git · `main` |
| SET-14–17 · motywy | Nowy pakiet `crates/bc-theme/`. Format, dziedziczenie i walidacja palety według §6.12. | Przykładowy motyw dziedziczy brakujące kolory. Testy wykrywają cykl, zły kolor i brak bazy. Błędne dane zachowują poprzednią paletę. | Gotowe `a32af5e`: [`crates/bc-theme`](../crates/bc-theme/src/lib.rs), przykład `themes/sliwka.json`, wczytywanie w [`bc-app/src/themes.rs`](../crates/bc-app/src/themes.rs) z `settings.json` w katalogu konfiguracji. Brak wyboru motywu w Ustawieniach i przeładowania na żywo. | Sonnet / theme · `main` |
| PNL-05 / GIT-11 · pliki | `crates/bc-platform/src/files/`. Lista dzieci katalogu i odczyt dokumentu z identyfikatorem rewizji według §6.8. | Rozdzielone projekty, odrębne wyniki dla tekstu, pliku binarnego, zbyt dużego pliku i błędu dostępu. Zmiana na dysku wykrywana przed zapisem. | Gotowe `a32af5e`: [`bc-platform/src/files`](../crates/bc-platform/src/files/mod.rs), `DocumentService`. Brak panelu plików. | Sol / files · `main` |
| M0a / M0b · testy systemowe | Oddzielne raporty w `docs/testy/` dla macOS, X11 i Wayland. Użyć tymczasowego profilu `BETTER_CODE_DATA_DIR`. | Zapisać rewizję, OS, CPU, backend, profil ACP, wynik wyboru modelu, odpowiedzi, Stop i wznowienia. Pominąć treści rozmów i poświadczenia. | Gotowe: [macOS arm64](testy/macos-arm64.md) `b081713`, [X11 i Wayland](testy/linux-x11-wayland.md) w CI od `5011630`. Bez prawdziwych dostawców. | Sonnet / macOS + Codex / Linux · `main` |

**Kolejne wolne zadania** (po `a32af5e`, każde w osobnym zakresie):

| Zadanie | Zakres | Warunek odbioru | Stan | Właściciel i gałąź |
|---|---|---|---|---|
| PRV-07b · klucz API w Ustawieniach | Pole klucza na ekranie Dostawcy (zastępuje „wkrótce”), zapis przez `SystemSecretStore` na wątku blokującym, przekazanie klucza tylko w prywatnym środowisku wybranego adaptera. | Klucz nie trafia do UI po zapisie, logów ani SQLite. Usunięcie działa. Brak magazynu pokazuje komunikat. | Wolne | — |
| SET-14b · wybór motywu | Strona „Wygląd” w `settings::Page`: lista `ThemeStore::themes`, podgląd `preview`, zapis do `settings.json`, przeładowanie pliku bez restartu. | Błędny plik pokazuje diagnostykę i zachowuje poprzednią paletę. | W toku | Sonnet / motywy · `main` |
| PNL-05b · panel plików | Drzewo z `DocumentService::list_children` i podgląd dokumentu, oznaczenia z `git::status`. | Duże katalogi nie blokują UI. Ścieżki spoza projektu odrzucone. | Gotowe `86ba0cd` ([panel](../crates/bc-ui/src/files.rs), [port](../crates/bc-engine/src/files.rs), [dysk](../crates/bc-platform/src/files/project.rs)): drzewo ładowane leniwie poza wątkiem UI, gałąź i oznaczenia Git (także na folderach nadrzędnych), podgląd z numerami linii, odświeżanie po turze i po narzędziu zapisującym, ⌘⇧E / Ctrl+Shift+E. Sprawdzone: testy jednostkowe (ścieżki spoza folderu i dowiązania odrzucone), zrzut z testu wizualnego, okno na Macu z atrapą agenta (nowy plik agenta pojawia się po zgodzie). Brakuje: edycji, obserwacji zmian na dysku (tylko po turze i przyciskiem), kolorowania składni, przewijania w poziomie, wyszarzania `.gitignore`, nawigacji klawiaturą i zapamiętania stanu panelu. Niesprawdzone na Windows i Linuksie. | Opus / koordynator · `main` |
| DSK-03b · pobieranie aktualizacji | Publikacja podpisanego `update-v1.json` w `release.yml` (klucz prywatny tylko w sekrecie CI), pobranie i weryfikacja przez `bc-update`, instalacja po zamknięciu. | Zmieniony manifest lub paczka blokują instalację. Możliwy powrót do poprzedniej wersji. | Wolne | — |
| MAC-01 · skróty i menu macOS (P1) | Menu aplikacji z Cmd+Q, Cmd+H, Cmd+M, Cmd+W oraz menu Edycja i Okno (DSK-06). [Raport v0.2.0](testy/macos-v0.2.0.md). | Skróty działają w wydaniu na Macu. Cmd+Q zamyka sesje jak zwykłe wyjście. | Gotowe `6980083`: [`bc-ui/src/menus.rs`](../crates/bc-ui/src/menus.rs). Cmd+H, M, W i Q sprawdzone w lokalnej paczce, Cmd+Q także w wydaniu `v0.2.1`; kopiowania i wklejania z menu nie sprawdzono. | Sonnet / poprawki z Maca · `main` |
| ERR-01 · limit konta zamiast błędu połączenia (P2) | Rozpoznać odpowiedź o limicie (np. Codex „usage limit”), pokazać ją raz, bez „Sprawdź logowanie” i bez stanu „Rozłączono”. | Test na atrapie ACP z błędem limitu. | Gotowe `650cc57`: tura kończy się, sesja zostaje ([`bc-agent`](../crates/bc-agent/src/lib.rs)). Sprawdzone na atrapie; prawdziwego limitu po poprawce nie wywołano. | Sonnet / poprawki z Maca · `main` |
| SET-03b · zapamiętanie motywu (P2) | Zapis jasny/ciemny/systemowy w ustawieniach, domyślnie motyw systemu zamiast `theme::apply(true, cx)`. | Po restarcie wraca wybrany motyw, tryb systemowy śledzi zmianę. | Gotowe `5cfadc0` i `10117ec` (ikona trybu systemowego). Zapis po restarcie sprawdzony; zmiany wyglądu systemu w trakcie pracy nie sprawdzono na urządzeniu. | Sonnet / poprawki z Maca · `main` |
| UI-01 · drobne poprawki z Maca (P3) | Zawijanie tekstu o starszej instalacji na ekranie Dostawców, nazwa modelu zamiast id po restarcie. | Zrzuty przed i po. | Gotowe `b13c048`. Rozmowy sprzed tej zmiany pokazują id trybu i wysiłku do pierwszego połączenia z agentem. | Sonnet / poprawki z Maca · `main` |
| TML-07 / TML-09 · narzędzia w rozmowie (P1) | Przekazać wywołania narzędzi ACP do rozmowy i bazy: nazwa, stan, wyjście, różnice w plikach. Rozdzielać wypowiedzi sprzed i po narzędziu, zgody pokazywać w miejscu pytania. | Testy na atrapie ACP. Historia po restarcie zawiera te same wpisy. | Gotowe `a8a1391`: [`transcript.rs`](../crates/bc-agent/src/transcript.rs), [`activity.rs`](../crates/bc-ui/src/activity.rs), schemat 10. Bez próby z prawdziwymi adapterami; rozumowania (`agent_thought_chunk`) i planów nie pokazuje. | Sonnet / poprawki z Maca · `main` |
| TML-12 · treść na karcie zgody (P1) | Karta zgody na zapis lub edycję pokazuje ścieżkę i różnice. | Test na atrapie ACP, zrzut z testu wizualnego. | Gotowe `a8a1391`: diff na karcie zgody ([`diff.rs`](../crates/bc-ui/src/diff.rs)). Narzędzie bez treści (np. MCP) pokazuje sam tytuł. | Sonnet / poprawki z Maca · `main` |
| UI-02 · tekst użytkownika i tryb po restarcie (P2) | Wiadomość użytkownika jako zwykły tekst (znika np. `<nr>`). Selektor trybu i wysiłku widoczny przed otwarciem sesji. | Zrzuty z testu wizualnego. | Gotowe `b13c048`: tekst zaznaczalny bez markdown, wybory widoczne przed otwarciem sesji. | Sonnet / poprawki z Maca · `main` |
| M0c · prawdziwi dostawcy | Odpowiedź, Stop i wznowienie na koncie testowym na macOS i Linuksie z pulpitem, logowanie z ekranu Dostawcy. | Raport w `docs/testy/` bez treści rozmów i poświadczeń. | Wolne | — |
| AGT-IDLE · długie polecenia (P2) | Strażnik bezczynności w `bc-agent` zamyka sesję po 120 s bez aktualizacji, także gdy trwa długie polecenie narzędzia. Uwzględnić narzędzia w toku. | Test na atrapie ACP z narzędziem milczącym dłużej niż limit. Zawieszony agent bez narzędzia nadal jest zamykany. | Gotowe `713934f`: strażnik czeka, dopóki trwa narzędzie (test na atrapie z czasem wstrzymanym). Zawieszone narzędzie trzyma sesję do Stop. | Opus / koordynator · `main` |
| TML-12b · argumenty na karcie zgody (P2) | Dla narzędzi bez treści (np. MCP) pokazać na karcie zgody argumenty z `rawInput`, z limitem rozmiaru, bez zapisu do bazy. | Test na atrapie ACP. | Wolne | — |
| M0c · próba narzędzi z prawdziwymi agentami | Zapis pliku, edycja i polecenie w Claude, Codex i Kilo na koncie testowym: wiersze narzędzi, diff na karcie zgody, wyjście polecenia, historia po restarcie. | Raport w `docs/testy/` bez treści rozmów i poświadczeń. | Wolne | — |

Jedna osoba scala wspólne punkty integracji w `bc-engine`, `bc-app` i `bc-ui/src/{lib,view}.rs` oraz uzgadnia zmiany w `Cargo.lock`. Panel plików może połączyć statusy Git i dokumenty po ustaleniu wspólnego sposobu identyfikowania ścieżek względem projektu. Prace nad DSK-03 można zacząć od lokalnych próbek manifestu i testowych kluczy zgodnie z §6.14.

## Poprawki po próbie v0.2.0 na Macu · 13 grudnia 2026

Rewizje `b13c048`…`a8a1391` usuwają błędy z [próby v0.2.0](testy/macos-v0.2.0.md) i z próby napisania małej aplikacji: brak menu i skrótów, limit konta pokazywany jako błąd połączenia, niezapisywany motyw, znikające `<…>` z wiadomości użytkownika, sklejone wypowiedzi, zgody pod odpowiedzią zamiast w miejscu pytania, niewidoczne narzędzia i zapis zatwierdzany bez podglądu. Serwer uruchomiony przez agenta przez `nohup` nadal działa po zamknięciu aplikacji, tak jak w terminalu.

- **Testy lokalne** (macOS 27.2 arm64): formatowanie, Clippy z `-D warnings`, 152 testy workspace, testy instalatora i `xtask test-release`.
- **Na urządzeniu:** lokalna paczka `.app` z programem debug i oddzielnym katalogiem danych. Narzędzia, diff, zgodę, limit i historię po restarcie przeszedł skryptowany agent ACP podstawiony przez `BETTER_CODE_AGENTS_DIR`, bez kont dostawców.
- **Migracja:** kopia bazy z próby v0.2.0 (schemat 7) otwiera się jako schemat 10. Zgody zapisane wcześniej nie mają miejsca w tekście i zostają pod odpowiedzią. v0.2.0 nie otworzy bazy po migracji; kopia sprzed niej zostaje w katalogu danych.
- **Nie sprawdzono:** prawdziwych adapterów (format wyjścia poleceń Codex i komunikaty limitu przyjęto z kodu adapterów), Windows i Linuksa poza CI. Poprawki są w wydaniu `v0.2.1`; v0.2.0 ich nie zawiera.
- **Wydanie:** [`v0.2.1`](https://github.com/whoyoux/better-code-rust/releases/tag/v0.2.1) z tagu `4a6ab7b`. Trzy paczki zbudowane w [Release builds](https://github.com/whoyoux/better-code-rust/actions/runs/49108553069). Paczkę macOS arm64 pobrano na MacBooka Air M1: suma SHA-256, `codesign`, `stapler validate` i Gatekeeper (`Notarized Developer ID`) przeszły, a skryptowany agent przeszedł w niej narzędzia i zgodę. Właściciel zainstalował `v0.2.1` na Windows i potwierdził, że agent utworzył folder z plikiem zgodnie z prośbą (dostawcy, wierszy narzędzi i karty zgody nie opisano). Paczki Linux nie uruchomiono. Paczki macOS nie otwierano z atrybutem kwarantanny.

## Narzędzia wydaniowe · 13 grudnia 2026

Rewizja `f393242` przeniosła budowanie paczek, testy, podpis macOS i instalator adapterów do Rust. [Instrukcja budowania](../README.md#budowanie-w-trybie-release) i [plan](T3-FUNKCJE-I-ARCHITEKTURA-RUST.md#616-narzędzia-projektu-bez-pythona) opisują dostępne polecenia.

- [Testy GitHub Actions](https://github.com/whoyoux/better-code-rust/actions/runs/49098485465) przeszły na Windows, macOS i Ubuntu. Na Windows wykonano 91 testów workspace, w tym 12 testów `xtask`, oraz dwa testy instalatora CLI. W oddzielnym katalogu polecenie `cargo xtask install-agents kilo` zainstalowało adapter i przy drugiej próbie rozpoznało zgodną wersję.
- [Przebieg z notaryzacją](https://github.com/whoyoux/better-code-rust/actions/runs/49098484459) zbudował trzy paczki. Po pobraniu każdej sprawdzono zawartość i sumę SHA-256. Weryfikacja końcowego ZIP-a na macOS przeszła przez `codesign` i `stapler validate`. Gatekeeper potwierdził `accepted, source=Notarized Developer ID`.
- To była próba bez publikowania tagu. Testy integracyjne uruchamiają małe aplikacje próbne. Do sprawdzenia na urządzeniach pozostaje pierwsze otwarcie właściwej aplikacji po pobraniu z przeglądarki.

## macOS ARM64 · 12 grudnia 2026

W rewizji `a07672f` [testy na macOS w GitHub Actions](https://github.com/whoyoux/better-code-rust/actions/runs/49034568925/job/150826249453) objęły formatowanie, Clippy i 48 testów Rust. [Budowanie paczki](https://github.com/whoyoux/better-code-rust/actions/runs/49034568907/job/150826249062) zakończyło się powodzeniem po trzech testach pakowania i powtórzeniu testów Rust w trybie release.

Po pobraniu archiwum potwierdzono sumę SHA-256, wykonywalny plik Mach-O arm64, ikonę B3 osadzoną w programie i zgodność zasobu ICNS wskazanego przez `Info.plist` z produkcyjnym PNG dla macOS.

### Próba na MacBooku Air M1

Na macOS 27.2.1 arm64 uruchomiono paczkę z rewizji `a07672f` z oddzielnym katalogiem danych. Okno Better Code miało rozmiar 1120 × 751. Zrzuty ekranu potwierdziły znak B3 na pasku tytułu oraz w Docku.

Wersję z funkcją `bc-ui/visual-test` zbudowano z `dd1db1d` (ten sam kod). W osobnym profilu bez logowania Claude Code zwrócił 5 modeli, Kilo Code 413, a Codex zażądał uwierzytelnienia. Sprawdzono jasne i ciemne menu, wyszukiwanie DeepSeek, wybór Sonnet 5.5 i odtworzenie DeepSeek V3 po restarcie. Zmiana dostawcy zachowała poprzednią przykładową rozmowę i przeniosła szkic. Anulowanie pozostawiło ustawienia bez zmian.

Test GPUI wywoływał metody aplikacji. Bez uprawnień Dostępności nie sprawdzono kliknięć ani klawiatury. Nie wysyłano promptów. Oczekiwane błędy testu katalogu przy braku logowania i braku Node.js wywołały dwa raporty diagnostyczne procesu testowego.

| Problem (12–13 grudnia 2026 r.) | Stan |
|---|---|
| Node.js poza ścieżką aplikacji graficznej | ✅ Naprawione w `c1a4787`. Launcher macOS szuka też w Vite+, Volta, nvm i Homebrew. Na MacBooku Air paczka uruchomiona przez `open` z `PATH=/usr/bin:/bin:/usr/sbin:/sbin` znalazła `~/.vite-plus/bin/node`. Claude Code (14), Kilo Code (413) i Codex (10) zwróciły modele. Nie sprawdzono Volta, samego nvm ani Homebrew na żywo. |
| Podpis paczki macOS | ✅ Naprawione w `cf4f026`–`60adc45`. Na `macos-15` w Actions: Developer ID z hardened runtime, notaryzacja zaakceptowana, bilet zszyty. Na kopii z końcowego ZIP-a: `codesign --verify --strict` z wymaganiem Developer ID, `stapler validate` i `spctl`: `accepted, source=Notarized Developer ID`. Do sprawdzenia: pobranie przez przeglądarkę i pierwsze otwarcie na Macu użytkownika. |
| Sporadyczne zawieszenie próby Kilo | ✅ Zabezpieczone w `c1a4787`. Zmiana ustawienia ma limit 10 s, potem `$/cancel_request` i można ją ponowić. Powiadomienie agenta nie kończy oczekującej zmiany. Na MacBooku: sonda 10/10 (4,3–4,7 s) i wybór modelu w GUI 5/5. Pierwotnego zawieszenia nie odtworzono, limit potwierdzają testy. |
| Codex usuwa model z `config.toml` po zmianie | Ograniczenie adaptera: po wybraniu innego modelu `gpt-5.6-sol` znika z listy. Sonda zgłasza to jako WARN (`effed9d`). |

## Dostawcy · warstwa bez UI · 13 grudnia 2026

Na Windows 11 x86_64 sprawdzono na żywo przypięte adaptery (Claude 0.117.1, Codex 2.14.1, Kilo 7.8.32):

| Dostawca | Stan logowania (pasywnie) | Ogłaszane logowanie | Wylogowanie |
|---|---|---|---|
| Claude | `--cli auth status --json`, czytane jest tylko pole `loggedIn` | terminal: `claude-ai-login`, `console-login` (tylko gdy klient zgłosi `auth.terminal`) | ACP `logout` |
| Codex | `codex login status` z pakietu adaptera, kod wyjścia | agent: `chat-gpt` (`authenticate`); `api-key` czeka na PRV-07 | ACP `logout` |
| Kilo | `kilo auth list`, liczba poświadczeń i zmiennych | `kilo-login` bez typu, z `_meta.terminal-auth` (program `opencode`), uruchamiany jako `kilo auth login` | `kilo auth logout` w terminalu |

Claude otwiera `session/new` także bez logowania, dlatego jednoznaczne „niezalogowano” z polecenia stanu ma pierwszeństwo przed udaną sesją. Kilo w świeżym profilu czasem pada, gdy dwa jego procesy startują naraz. Polecenie stanu i ACP biegną więc po kolei. Z pustymi `CLAUDE_CONFIG_DIR`, `CODEX_HOME` i katalogiem domowym Kilo wszystkie trzy dały „Niezalogowany”, a z kontami użytkownika „Gotowy” (tryb zwykły i głęboki).

`npm ci --ignore-scripts` do osobnych katalogów `agents/v2/<dostawca>` dał działające adaptery: `acp_probe -- all` przeszło `initialize` i `session/new` dla każdego. Ponowna instalacja zastępuje katalog dopiero po sukcesie. Przy niedostępnym rejestrze aplikacja zgłasza brak połączenia i zostawia poprzednią instalację. Okno `cmd` z neutralnym poleceniem otworzyło się z przekazanymi zmiennymi i katalogiem. Testy: formatowanie, Clippy ze wszystkimi funkcjami, `cargo test --workspace` i ówczesne testy pakowania (teraz `cargo xtask test-release`).

Migracja do schematu 7 dodaje tabelę `provider_settings`. Starsze kompilacje nie otworzą tej bazy.

## Ostatnia kontrola wyboru modelu

Na Windows 11 x86_64 przeszło 48 testów Rust, formatowanie, Clippy ze wszystkimi funkcjami i kompilacja `bc-app`. Wcześniejsza sonda `cargo run -p bc-app --example acp_probe --locked -- all --settings` potwierdziła przełączenie modelu i otwarcie kolejnej sesji z wybranymi opcjami dla wszystkich trzech agentów.

W próbie GPUI Claude Code zwrócił 14 modeli, Codex 9, a Kilo Code 413. Liczby zależą od konta i wersji adaptera. Symulowane kliknięcia w oknie GPUI otworzyły menu, przełączyły kartę na Kilo Code, zamknęły menu bez wyboru i po ponownym otwarciu wybrały model Codexa. Osobne próby potwierdziły zachowanie szkicu, wyszukiwanie DeepSeek, wybór modelu innego dostawcy z przykładowej rozmowy oraz odtworzenie nazwy i ikony Opus 5.5 i DeepSeek V3 po restarcie.

Migracja SQLite do schematu 6 dodaje tabelę `default_model`. Przed migracją istniejącej bazy aplikacja zapisuje kopię `state-v<wersja>-<czas>.db`. Starsze kompilacje nie otworzą bazy w schemacie 6.

Do powtórzenia próby ustaw `BETTER_CODE_DATA_DIR` na osobny katalog, `BC_UI_CAPTURE` na ścieżkę PNG, a `BC_UI_AGENT` na `Claude Code`, `Codex` lub `Kilo Code`. Opcjonalne `BC_UI_PICK` przyjmuje identyfikator z katalogu agenta. Polecenie `cargo run --locked -p bc-app --features bc-ui/visual-test` otwiera sesję ACP, zapisuje klatkę i zamyka okno bez wysyłania promptu.

Do sprawdzenia wyszukiwania użyj `BC_UI_FILTER=deepseek` z Kilo Code. W osobnej próbie ustaw `BC_UI_DISMISS=1` bez `BC_UI_PICK`, aby sprawdzić anulowanie. `BC_UI_EXISTING=1` z innym dostawcą i jego `BC_UI_PICK` sprawdza przeniesienie szkicu i zachowanie pierwotnego wątku. Aby sprawdzić restart, uruchom aplikację ponownie w tym samym katalogu danych z samym `BC_UI_CAPTURE`.

## Po zakończeniu zadania

Zaktualizuj właściwy wiersz o rewizję, wynik testów, otwarte problemy i kolejny krok. Oddziel wynik kompilacji od próby na działającym systemie. Jeżeli zmienia się sposób uruchomienia lub obsługi aplikacji, popraw również [README](../README.md).
