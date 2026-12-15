# DSK-03h · awaria przed wejściem do main na Windows

W paczce Velopack skrót i instalator uruchamiają `better-code.exe`.
Ten program obsługuje szybkie wywołania instalatora i uruchamia sąsiedni
`better-code-ui.exe` z argumentami użytkownika. Przy zwykłym starcie od razu
kończy pracę. Podczas próby N+1 obserwuje proces do pierwszej zmiany znacznika
DSK-03f. Jeśli nie uda się utworzyć procesu lub proces zakończy się błędem bez
zmiany znacznika, program pod blokadą `state.lock` ponownie sprawdza znacznik
i zapisuje jedną próbę. Trzeci start korzysta z weryfikacji i powrotu DSK-03f.
Po zapisaniu próby i zwolnieniu `state.lock` pokazuje komunikat (DSK-03j):
po pierwszym błędzie prosi o ponowne uruchomienie, po drugim zapowiada powrót
do poprzedniej wersji przy następnym uruchomieniu.
Zawieszenie procesu, awaria samego programu startowego i brak biblioteki
wymaganej przez oba programy pozostają poza zakresem.

## Próba na urządzeniu

1. Przygotować osobny identyfikator Velopack, katalogi danych i adapterów,
   klucz testowy i serwer lokalny jak w [próbie DSK-03f](m0d-windows.md).
   Zainstalować podpisaną wersję N i zapisać rozmowę z atrapą ACP.
2. W kopii testowej N+1 dodać import unikatowej biblioteki DLL wyłącznie do
   `better-code-ui.exe`. Pominąć DLL podczas pakowania, podpisać wynik testowym
   kluczem. Sprawdzić tablice importów obu programów i brak DLL w PATH.
3. Zainstalować aktualizację po zamknięciu bazy. Wyłączyć serwer. Po pierwszym
   i drugim uruchomieniu zamknąć ewentualny komunikat systemowy o brakującej
   bibliotece. Potwierdzić błąd ładowania przed main i kolejno 1 oraz 2 w polu
   `starts` pliku `recovery/attempt.json`. Sprawdzić niezmienioną sumę `state.db`.
4. Trzeci raz uruchomić skrót. Sprawdzić w logu, że Update.exe czeka na PID
   programu startowego i przywraca N z lokalnego podpisanego pakietu.
   Potwierdzić ostrzeżenie w N, pełną historię ostatniej tury, wynik `ok`
   zapytania `PRAGMA integrity_check` i brak naruszeń kluczy obcych.
5. Uruchomić N ponownie, włączyć serwer z tym samym wydaniem N+1 i potwierdzić,
   że blokada wadliwej wersji wyklucza kolejną instalację. Odinstalować kopię
   testową i usunąć jej pliki.

## Próba na Windows 15 grudnia 2026 r. · `8a3b6dc`

Zwykłe konto, Windows 11 Pro 26H2 (10.0.26300.10251, x64), AMD Ryzen 7 9800X3D.
Rust 1.100.1, `vpk` i crate Velopack 1.2.161, .NET SDK 10.0.403.
Próbę prowadził Claude Opus 5.5 w osobnym wątku na PC.

### Przygotowanie

- Źródła z `git archive 8a3b6dc` w katalogu tymczasowym. N = 0.3.0, N+1 = 0.3.1,
  `cargo xtask release --velopack`, opt-level 0.
- Osobny pakiet i skrót „Better Code DSK-03h”, jednorazowy klucz Ed25519, serwer
  na 127.0.0.1, wydzielone `BETTER_CODE_DATA_DIR` i `BETTER_CODE_AGENTS_DIR`.
- Pozostałe zmiany tylko w kopii: HTTP na loopback z zachowanym pobieraniem kopii N,
  wyłączony magazyn kluczy, odmowa startu bez wydzielonych katalogów, pominięty krok
  `cargo test` w `xtask release`. Program startowy, odzyskiwanie i instalator bez zmian.
- N+1 dostała import `dsk03h_missing_7c1e.dll` przez opcje linkera tylko dla UI.
- Dwie tury z atrapą ACP zapisał `acp_probe --usage` z tej samej kopii, nie okno N.

### Wyniki

| Krok | Wynik |
|---|---|
| Instalacja N przez `Setup.exe`, start ze skrótu, historia na liście | Zaliczone. |
| Brak DLL tylko w UI N+1 | Zaliczone. Według `dumpbin` jedyna różnica importów UI to brakująca DLL. Program startowy jej nie importuje. |
| Pobranie N+1 i podpisanej kopii N, instalacja po zamknięciu okna | Zaliczone. Zainstalowana 0.3.1, `starts` = 0, brak WAL i SHM. |
| Pierwszy i drugi start bez serwera | Zaliczone. UI kończy się kodem `0xC0000135`, `starts` wynosi 1 i 2, suma `state.db` bez zmian. |
| Trzeci start bez serwera | Zaliczone. Update.exe przywrócił 0.3.0 z lokalnego pakietu i uruchomił ją w około 1 s, bez okna błędu. |
| Ostrzeżenie w N | Zaliczone: „Wersja 0.3.1 nie uruchomiła się. Przywrócono 0.3.0 i zablokowano wadliwą aktualizację.” |
| Historia i integralność | Zaliczone. Obie tury widoczne, `integrity_check` = `ok`, brak naruszeń kluczy obcych, suma bazy jak przed aktualizacją. |
| Blokada N+1 po włączeniu serwera | Zaliczone. N sprawdziła wydanie, nie pobrała plików i po zamknięciu pozostała 0.3.0. |
| Deinstalacja i sprzątanie | Zaliczone. Usunięto kopię testową i pliki próby, zwykła instalacja pozostała. |

### Co widzi użytkownik

Przy dwóch pierwszych startach pojawia się tylko systemowe okno błędu z nazwą
brakującej DLL i radą ponownej instalacji. Better Code nie informuje, że kolejne
uruchomienie przywróci poprzednią wersję. `starts` rośnie dopiero po zamknięciu okna.

### Ograniczenia

- Jeden przebieg, wyjście z N bez restartu. Skrót uruchamiał skrypt z jawnie
  ustawionym domyślnym trybem błędów Windows.
- Przy instalacji N+1 Update.exe zapisał `Failed to wait for parent process to exit`
  i kontynuował, instalacja się udała. Prawdopodobnie proces już się zakończył.
- Niesprawdzone: wyjście z restartem, kilka uruchomień przy otwartym oknie błędu,
  restart systemu przed jego zamknięciem, ręczne sprawdzenie aktualizacji po blokadzie,
  zawieszenie procesu, awaria programu startowego, Authenticode i SmartScreen
  oraz pełna optymalizacja.

## Komunikat po nieudanym starcie (DSK-03j), Windows, 15 grudnia 2026 r. · `21c5a6d`

Zwykłe konto, Windows 11 Pro (10.0.26300, x64), Rust 1.100.1, `vpk` i crate Velopack 1.2.161.
Próbę prowadził Claude Opus 5.5 w osobnym wątku na PC. Przygotowanie jak w próbie DSK-03h:
kopia z `git archive`, N = 0.3.0, N+1 = 0.3.1, opt-level 0, osobny pakiet i skrót
„Better Code DSK-03j”, jednorazowy klucz, serwer na 127.0.0.1, wydzielone katalogi, atrapa ACP.
Program startowy, odzyskiwanie i instalator bez zmian. Tylko UI N+1 importuje brakującą
`dsk03j_missing_5e2a.dll`.

### Wyniki komunikatu

| Krok | Wynik |
|---|---|
| `Setup.exe`, zwykły start N, aktualizacja, deinstalacja | Zaliczone. Brak komunikatu programu startowego. |
| Instalacja N+1 po zamknięciu okna | Zaliczone. 0.3.1, `starts` = 0, brak WAL i SHM. |
| Start 1, otwarte okno systemowe o DLL | Zaliczone. Brak komunikatu Better Code, `starts` = 0. |
| Start 1, po zamknięciu okna systemowego | Zaliczone. UI kończy się kodem `0xC0000135`. Okno „Better Code”: „Wersja 0.3.1 nie uruchomiła się. Uruchom Better Code ponownie.” |
| Start 2 | Zaliczone. Ta sama kolejność, `starts` = 1 do zamknięcia okna systemowego. Okno „Better Code”: „Wersja 0.3.1 znowu się nie uruchomiła. Następne uruchomienie Better Code przywróci poprzednią wersję.” |
| Stan przy otwartym komunikacie 1 i 2 | Zaliczone. `starts` = 1 i 2, wyłączna blokada `state.lock` do przejęcia, suma `state.db` bez zmian. |
| Pierwszy plan | Komunikat 2 był na pierwszym planie, gdy skrót uruchomiło kliknięcie w aktywnym oknie. Komunikat 1 nie był: skrót uruchomił skrypt w tle. |
| Start 3 bez serwera, komunikat 2 wciąż otwarty | Zaliczone. Update.exe przywrócił 0.3.0, okno N pojawiło się po około 2 s. Brak nowego komunikatu programu startowego. |
| Otwarty komunikat 2 podczas powrotu | Update.exe sam zakończył program startowy ze startu 2, więc komunikat zniknął. |
| Ostrzeżenie w N | Zaliczone: „Wersja 0.3.1 nie uruchomiła się. Przywrócono 0.3.0 i zablokowano wadliwą aktualizację.” |
| Historia i integralność | Zaliczone. Obie tury widoczne w oknie, `integrity_check` = `ok`, brak naruszeń kluczy obcych, suma `state.db` jak przed aktualizacją. |
| Blokada 0.3.1 po włączeniu serwera | Zaliczone. N odczytała tylko `releases/latest`, nic nie pobrała i po zamknięciu pozostała 0.3.0. |
| Deinstalacja i sprzątanie | Zaliczone. Usunięto kopię testową i pliki próby, dane zwykłej instalacji bez zmian. We wspólnym `velopack.log` zostały wpisy instalatora testowego. |

### Importy programu startowego

`dumpbin /imports` pokazuje te same 19 bibliotek co w programie zbudowanym z `8a3b6dc`
z tymi samymi opcjami. Nowych DLL nie ma, `comctl32` nie doszła. Doszła funkcja
`MessageBoxW` z importowanej już wcześniej `user32.dll`.

Wszystkie poza `vcruntime140.dll` należą do Windows. Ta pochodzi z Visual C++
Redistributable i była importowana już w `8a3b6dc`. Importuje ją też UI, więc bez niej
nie wystartuje żaden z programów i nie będzie komunikatu ani powrotu do N (zadanie DSK-03k).

### Ograniczenia próby komunikatu

- Jeden pełny przebieg. Pierwszą parę pakietów przebudowano z powodu błędu w zmianie testowej.
- Okno systemowe o DLL zamykał `WM_CLOSE` ze skryptu. Po ręcznym kliknięciu OK pierwszy
  plan może zachować się inaczej. Skrót uruchamiał skrypt, nie Eksplorator.
- Niesprawdzone: start 2 przy otwartym komunikacie 1, start 3 po zamknięciu komunikatu 2,
  deinstalacja przy otwartym komunikacie, system bez Visual C++ Redistributable,
  pełna optymalizacja, Authenticode i SmartScreen.

## Start bez Visual C++ Redistributable (DSK-03k), Windows, 15 grudnia 2026 r. · `641749c`

**Wynik częściowy.** Programy w paczkach nie wymagają Visual C++ Redistributable według
tabel importów, a program z ZIP-a nie ładuje jego bibliotek. Startu na czystym Windows
nie sprawdzono, bo na PC nie ma Windows Sandbox.

Windows 11 Pro 26H2 (26300.10251), Ryzen 7 9800X3D, GeForce RTX 5070 Ti. System ma
zainstalowany Redistributable. Paczka 0.3.0 z CI (przebieg 49510781641, ta sama rewizja),
wydzielone katalogi danych i adapterów, `PATH` tylko z katalogami Windows, bez kont
i promptów. Próbę prowadził Claude Opus 5.5 w osobnym wątku na PC.

| Sprawdzenie | Wynik |
|---|---|
| Sumy SHA-256 plików artefaktu | Zaliczone. |
| Importy zwykłe i opóźnione: `Setup.exe`, Update.exe, program startowy, UI z pakietu i z ZIP-a, program pomocniczy Velopack | Zaliczone. Brak bibliotek Redistributable. Paczki nie zawierają DLL. |
| Start `better-code.exe` z ZIP-a | Zaliczone. Pełny interfejs, bez okna błędu, proces działał po 16 s, zamknięcie z kodem 0. |
| Załadowane moduły (85) | Zaliczone. Brak `vcruntime*` i `msvcp140*`. Biblioteki CRT tylko z Windows: `ucrtbase`, `msvcp_win`, `msvcrt`. |
| Zwykła instalacja i jej dane | Bez zmian. |
| Start na Windows bez Redistributable | **Niesprawdzone.** |
| Instalacja przez `Setup.exe`, start przez program startowy, deinstalacja | **Niesprawdzone.** Instalator z CI ma ten sam identyfikator co zwykła instalacja na tym PC. |

Moduły odczytano raz, na ekranie startowym. Nie sprawdzono bibliotek ładowanych później
ani składników agentów. W piaskownicy osobnym problemem może być brak sterownika GPU.

Próbę na czystym systemie odblokuje włączenie „Piaskownicy systemu Windows” w funkcjach
systemu (uprawnienia administratora i restart) albo maszyna wirtualna z czystym Windows.
