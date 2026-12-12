# Better Code Rust · stan prac

Stan kodu po `96f6e0c`, 12 grudnia 2026 r. Identyfikatory funkcji, granice pakietów i kryteria odbioru opisuje [plan](T3-FUNKCJE-I-ARCHITEKTURA-RUST.md#plan). Wersja testowa `v0.1.0` odpowiada `a7f2e2c`. Późniejsze zmiany wymagają nowszej kompilacji.

## Stan etapów

| Etap | Co działa i gdzie to znaleźć | Co pozostaje do sprawdzenia lub wdrożenia |
|---|---|---|
| M0a · częściowy odbiór | Cykl tury `449949e`, okno GPUI i trzy profile ACP `946c7d7`. Na Windows potwierdzono odpowiedź oraz Stop dla każdego agenta. | Natywne okno, odpowiedź i Stop na macOS arm64, Linuksie X11 i Wayland. [Wyniki i kryteria](T3-FUNKCJE-I-ARCHITEKTURA-RUST.md#testy). |
| M0b · w toku | Zgody `58387d2`, historia SQLite i obsługa przerwania `f6396ed`, projekty i wznowienie `d64263e`. | Powtórzyć wznowienie Codex na żywo. Sprawdzić zamknięcie aplikacji podczas oczekiwania na zgodę oraz odtworzenie wątku po restarcie na każdym systemie. |
| Opcje sesji · działa na Windows | Tryb `4a014d1`, model i rozumowanie `795bb5d`, wybór modelu z logo przed pierwszym promptem `96f6e0c`. Ustawienia zapisują się w wątku od pierwszej wiadomości. | Sprawdzić interakcję myszą i klawiaturą na pozostałych platformach. AGT-07 obejmuje również własny katalog modeli, który pozostaje do wdrożenia. |
| Interfejs · wdrożone elementy | Motywy jasny i ciemny `ffb731c`, ikony agentów i projektów `16e61e5`, logo modeli i zwijanie projektów `913dc4c`, znak aplikacji `e0dd0fe`. | Zwijanie grup działa w obrębie uruchomienia. Natywne ikony do sprawdzenia na macOS i X11, integracja z pulpitem Wayland do uzupełnienia. |
| M0c · otwarte | Aplikacja zna katalog projektu. PoC zawiera przykłady edytora i drzewa plików. | Przenieść edytor, drzewo, status Git, stronicowanie oraz motywy JSON. Zadania poniżej. |
| M0d · otwarte | Pakowanie `168179d` i publikacja z tagu `a7f2e2c`. | DSK-03 wymaga podpisanego manifestu, weryfikacji, instalacji po zamknięciu i próby powrotu do wcześniejszej wersji. |
| M1–M4 · plan | Część funkcji P0 działa w etapach M0. | Do odbioru M1 pozostają m.in. instalacja agentów z UI, logowanie, kolejka, załączniki, personalizacja i aktualizacje. Pozostałe warunki określają §9–10 planu. |

## Zadania do przekazania równolegle

Każdy wiersz można przekazać osobnemu agentowi na osobnej gałęzi z tej samej rewizji. Poniższe zakresy są wolne. Wpisz właściciela i gałąź przy przejęciu zadania.

| Zadanie | Zakres pierwszej zmiany | Warunek odbioru |
|---|---|---|
| GIT-01 · status Git | `crates/bc-platform/src/git/`. Odczyt i parser `git status --porcelain=v2 -z --branch`, wynik dla wskazanego katalogu. | Testy w repozytorium tymczasowym obejmują nowy plik, zmiany w indeksie i poza nim, zmianę nazwy, spacje i Unicode oraz katalog poza repozytorium. |
| SET-14–17 · motywy | Nowy pakiet `crates/bc-theme/`. Format, dziedziczenie i walidacja palety według §6.12. | Przykładowy motyw dziedziczy brakujące kolory. Testy wykrywają cykl, zły kolor i brak bazy. Błędne dane zachowują poprzednią paletę. |
| PNL-05 / GIT-11 · pliki | `crates/bc-platform/src/files/`. Lista dzieci katalogu i odczyt dokumentu z identyfikatorem rewizji według §6.8. | Rozdzielone projekty, odrębne wyniki dla tekstu, pliku binarnego, zbyt dużego pliku i błędu dostępu. Zmiana na dysku wykrywana przed zapisem. |
| M0a / M0b · testy systemowe | Oddzielne raporty w `docs/testy/` dla macOS, X11 i Wayland. Użyć tymczasowego profilu `BETTER_CODE_DATA_DIR`. | Zapisać rewizję, OS, CPU, backend, profil ACP, wynik wyboru modelu, odpowiedzi, Stop i wznowienia. Pominąć treści rozmów i poświadczenia. |

Jedna osoba scala wspólne punkty integracji w `bc-engine`, `bc-app` i `bc-ui/src/{lib,view}.rs` oraz uzgadnia zmiany w `Cargo.lock`. Panel plików może połączyć statusy Git i dokumenty po ustaleniu wspólnego sposobu identyfikowania ścieżek względem projektu. Prace nad DSK-03 można zacząć od lokalnych próbek manifestu i testowych kluczy zgodnie z §6.14.

## Ostatnia kontrola wyboru modelu

Na Windows 11 x86_64 przeszło 45 testów Rust, formatowanie i Clippy. Sonda `cargo run -p bc-app --example acp_probe --locked -- all --settings` potwierdziła przełączenie modelu i otwarcie kolejnej sesji z wybranymi opcjami dla wszystkich trzech agentów.

Próba GPUI uruchomiła obsługę wyboru z pustej rozmowy i zachowała szkic. W tym środowisku Claude Code zwrócił 14 modeli, Codex 9, a Kilo Code 413. Test potwierdził też wybór Sonnet w polu wiadomości. Liczby zależą od konta i wersji adaptera.

Do powtórzenia próby ustaw `BETTER_CODE_DATA_DIR` na osobny katalog, `BC_UI_CAPTURE` na ścieżkę PNG, a `BC_UI_AGENT` na `Claude Code`, `Codex` lub `Kilo Code`. Opcjonalne `BC_UI_PICK` przyjmuje identyfikator z katalogu agenta. Polecenie `cargo run --locked -p bc-app --features bc-ui/visual-test` otwiera sesję ACP, zapisuje klatkę i zamyka okno bez wysyłania promptu.

## Po zakończeniu zadania

Zaktualizuj właściwy wiersz o rewizję, wynik testów, otwarte problemy i kolejny krok. Oddziel wynik kompilacji od próby na działającym systemie. Jeżeli zmienia się sposób uruchomienia lub obsługi aplikacji, popraw również [README](../README.md).
