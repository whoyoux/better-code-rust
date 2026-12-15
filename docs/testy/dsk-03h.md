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
