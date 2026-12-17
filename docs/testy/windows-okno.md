# WIN-01: okno na Windows

17 grudnia 2026 r., rewizja `4209cc5` z poprawkami z gałęzi `integracja/win-01`, wersja release z `bc-ui/visual-test`. Próby w prawdziwym oknie, na atrapie ACP, w osobnych katalogach danych, bez kont i bez zainstalowanej aplikacji.

| | |
|---|---|
| System | Windows 11 Pro 26H2, 26300.10251, x64 |
| Komputer | AMD Ryzen 7 9800X3D, NVIDIA GeForce RTX 5070 Ti |
| Ekrany | 2560×1440 i 1920×1080, oba ze skalowaniem 100% |
| Powłoka | Windows PowerShell 5.1. `pwsh` nie jest zainstalowany |
| Git | 2.54.0 for Windows, `core.autocrlf=true` (domyślne) |

## Wyniki

Wszystkie próby z tabeli przeszły. Próby, których dotyczyły poprawki opisane niżej, powtórzono po nich; pozostałych nie powtarzano po każdej zmianie. Zrzuty obejrzano.

| Próba | Wynik |
|---|---|
| `BC_UI_EDIT` `steps`, `conflict`, `differences`, `question` | przeszły po poprawce Ctrl+F |
| `BC_UI_EDIT=large`, plik 2 MB | pisanie: p95 do 4,3 ms, najdłużej 7,2 ms. Kolory całego pliku po 4,5 s, najdłuższa przerwa przy otwieraniu 18,9 ms, przy konflikcie 21,4 ms |
| `BC_UI_DRAFTS` `write`, `restored`, `conflict` | oba teksty wracają po zabiciu procesu |
| `BC_UI_CHANGES` `steps`, `publish`, `branches`, `turns` | przeszły, także hook odrzucający commit i push do repozytorium na dysku |
| `BC_UI_CHANGES=large`, 20 000 plików | lista 3000 zmian po 0,5 s, najdłuższa klatka 2,6 ms |
| `BC_UI_CUT` `begin`, `after` | zmiany przerwanej tury i przerwane cofanie są wykryte |
| `BC_UI_HINTS` `missing`, `plan`, `steps`, `write`, `menu`, `hover` | aplikacja pobrała i zainstalowała przypięty serwer TypeScript w ok. 1,2 s |
| `BC_UI_HINTS=large` | pisanie: p95 do 4,4 ms, najdłużej 6,3 ms |
| `BC_UI_PDF`, także `locked` | 400 stron: otwarcie 26 ms, szukanie 0,2 s, kopiowanie, hasło złe i dobre |
| Obrazy i drzewo (`scripts/tests/file-panel.cjs`) | 9 z 9: SVG, jego kod, GIF, powiększenie, menu, zmiana nazwy, klawiatura |
| `BC_UI_TERMINAL`, Windows PowerShell | przeszła po poprawce Ctrl+C i Tab: polskie i chińskie znaki, zaznaczanie myszą, kopiowanie, wklejanie, 16 kolorów, ramka |
| `BC_UI_SUGGEST` `files`, `commands` | lista plików po 24 ms, ścieżka w wiadomości z `/` (tak jak na macOS) |
| `BC_UI_SEARCH`, 1000 tur | znalezione po 0,1 s |
| `BC_UI_NAMES` `write`, `restored` | przeszły |
| `BC_UI_TRUST` `ask`, `known` | przeszły, ścieżka folderu z `\`, bez `\\?\` |
| `BC_UI_CLOSING`, także `idle` | pytanie przed zamknięciem przy pracy, bez pracy okno zamyka się od razu. `ping` z terminala nie zostaje |
| `BC_UI_LIVE` | zmiany w ustawieniach i motywie widać po ok. 0,55 s |
| `BC_UI_EDGE` `drag`, `restored` | najdłuższa klatka 2,7 ms |
| `BC_UI_CODE` `show`, `diffs`, `large` | najdłuższa klatka 12,5 ms, 296 MiB |
| `BC_UI_THEME` | GitHub Light, One Dark Pro i Catppuccin Mocha |
| `BC_UI_SETTINGS` `general`, `appearance`, dostawcy | przeszły |
| `BC_UI_DESKTOP` `ask`, `keys`, `fail` | przeszły na atrapie skrótu; na pulpicie nic nie powstało |

Na zrzutach skróty mają postać „Ctrl+…”, czcionki i kolory są poprawne. W trakcie większości prób osobny program co kilka milisekund spisywał nowe okna: aplikacja, Git, serwer TypeScript i adapter nie pokazały okna konsoli. Bez niego przebiegły `EDIT` (poza `steps`), `CUT`, `NAMES`, `DRAFTS=conflict` oraz `CHANGES` `branches` i `large`. Po próbach nie został żaden proces uruchomiony przez aplikację.

Zrzuty: [terminal](windows-okno/terminal.png), [pytanie przed zamknięciem](windows-okno/zamykanie-pl.png), [cofnięta tura](windows-okno/cofanie-tury-pl.png), [podpowiedzi](windows-okno/podpowiedzi-pl.png), [PDF](windows-okno/pdf.png), [One Dark Pro](windows-okno/motyw-one-dark-pro.png).

## Błędy poprawione

1. **Ctrl+C nie przerywało programu w terminalu** (Windows, według kodu także Linux). GPUI Kit wiąże Ctrl+C z kopiowaniem w całym oknie, więc klawisz nie docierał do powłoki.
2. **Tab i Shift+Tab nie docierały do terminala.** GPUI Kit przenosi nimi fokus w oknie, więc powłoka nie uzupełniała poleceń. Powiązanie jest takie samo na wszystkich systemach, więc błąd powinien dotyczyć też macOS; tam go nie sprawdzono. Oba błędy pilnuje test w `terminal.rs`.
3. **Ctrl+F w edytorze pliku nie otwierało szukania w pliku** (od `b4929e7`, według kodu także na macOS). Skrót przejmowało szukanie w rozmowie.

Próby też wymagały zmian, bo część działała tylko na macOS: `TERMINAL` i `CLOSING` zakładały zsh, `DRAFTS` polecenie `kill`, a pomiary pamięci polecenie `ps`. `PDF` nie czekał na pierwszą klatkę.

## Błędy niepoprawione w tej próbie

Oba poprawił później koordynator w `5a489ec`. Na Windows potwierdziła je próba [WIN-03](windows-03.md).

1. **Ctrl+K, Ctrl+N, Ctrl+O, Ctrl+F i Ctrl+S w terminalu działają na okno, a nie na powłokę.**
   - Kroki: otwórz terminal, naciśnij Ctrl+K. Wynik: otwiera się wyszukiwanie rozmów. Oczekiwanie: klawisz trafia do powłoki, jak zakłada lista `NoAction` w `terminal::install`.
   - Przyczyna: skrót bez kontekstu ma w GPUI tę samą wagę co skrót terminala, a wygrywa dodany później.
   - Poprawka w `crates/bc-ui/src/lib.rs`, funkcja `run`: przenieść `terminal::install(cx);` z miejsca po `files::pdf::install(cx);` za główne `cx.bind_keys([...]);`, przed `if cfg!(target_os = "macos")`. Sprawdzono ją tymczasowo w oknie: Ctrl+K nie otwierał już wyszukiwania. Ctrl+N, Ctrl+O i Ctrl+S nie były sprawdzone osobno.
2. **Ctrl+Shift+Z nie ponawia zmiany w edytorze.** Na Windows działa tylko Ctrl+Y. VS Code obsługuje oba. Wystarczy dodać skrót w `editor::install`.

## Ograniczenia i drobne uwagi

- Przy `core.autocrlf=true` plik z końcami LF wraca po cofnięciu i przywróceniu tury z CRLF, tak jak po `git checkout`. Opisuje to [GIT-05](git-05.md).
- W widoku tury zmiana z innego programu pojawiła się po ok. 10 s. Git na Windows uruchamia się wolniej, a aplikacja celowo przeznacza na niego najwyżej dziesiątą część czasu (`PAUSE` w `changes.rs`).
- Polecenie działające wewnątrz PowerShella (np. `Start-Sleep`) nie ma osobnego procesu, więc według kodu zamknięcie okna o nie nie zapyta. Nie sprawdzono tego w oknie.
- PowerShell pisze parametry poleceń kolorem „jasny czarny”. W Catppuccin Mocha są słabo czytelne.
- Lista podpowiedzi przy prawej krawędzi okna dotyka jej, a ramka opisu jest ucięta ([zrzut](windows-okno/podpowiedzi-pl.png)).

## Jak powtórzyć

- `EDIT`, `CHANGES`, `HINTS` i `PDF` uruchamiano z `BC_UI_WINDOW=1440x900 BC_UI_FILES_WIDTH=700`.
- `TERMINAL` wymaga procesu nadrzędnego z włączoną obsługą Ctrl+C. Niektóre narzędzia (np. agent uruchamiający polecenia) ją wyłączają, a procesy potomne to dziedziczą i próba staje na Ctrl+C.
- `TERMINAL` i `CLOSING` dopisują po jednym wierszu do historii PowerShella użytkownika. Po tych próbach wiersze usunięto.

## Sprawdzenie kodu

Na tym komputerze przeszły `cargo fmt`, Clippy dla `bc-ui` i `bc-app` oraz 83 testy `bc-ui`. Testów całego projektu nie uruchomiono. Gałąź powstała z `4209cc5`; scala się z późniejszym `main` (`6f7e2de`) bez konfliktów, ale wyniku scalenia nie zbudowano.

## Nie sprawdzono

- `pwsh`, bo go nie ma, i skalowania innego niż 100%, bo wymagałoby zmiany ustawień systemu.
- Prawdziwej myszy, klawiatury i polskich znaków wpisywanych z klawiatury: zdarzenia wysyłały same próby.
- Przycisku zamykania okna: próba wysyła do okna to samo polecenie systemu (`WM_CLOSE`).
- Prawdziwych agentów, pushu na serwer w sieci i prawdziwego skrótu na pulpicie.
- Ctrl+C w terminalu aplikacji uruchomionej ponownie przez instalator aktualizacji.
