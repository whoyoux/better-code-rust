# DSK-03h · awaria przed wejściem do main na Windows

W paczce Velopack skrót i instalator uruchamiają `better-code.exe`.
Ten program obsługuje szybkie wywołania instalatora i uruchamia sąsiedni
`better-code-ui.exe` z argumentami użytkownika. Przy zwykłym starcie od razu
kończy pracę. Podczas próby N+1 obserwuje proces do pierwszej zmiany znacznika
DSK-03f. Jeśli nie uda się utworzyć procesu lub proces zakończy się błędem bez
zmiany znacznika, program pod blokadą `state.lock` ponownie sprawdza znacznik
i zapisuje jedną próbę. Trzeci start korzysta z weryfikacji i powrotu DSK-03f.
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

## Prompt do osobnego wątku na PC

```text
Na PC z Windows wykonaj samodzielnie tylko próbę DSK-03h w whoyoux/better-code-rust z aktualnego main. Bez subagentów i nowych wątków. Przeczytaj AGENTS.md, docs/PROCES-PRACY.md, wpis DSK-03h w docs/STAN-PRAC.md i kroki w docs/testy/dsk-03h.md oraz DSK-03f w docs/testy/m0d-windows.md.
Użyj CARGO_BUILD_JOBS=2, kopii tymczasowych, osobnego ID Velopack zgodnego z weryfikatorem, testowego Ed25519, serwera 127.0.0.1, atrapy ACP i wydzielonych BETTER_CODE_DATA_DIR oraz BETTER_CODE_AGENTS_DIR. Bez kont, odczytu kluczy użytkownika, zmian w zwykłej instalacji, tagów i wydań.
Sprawdź brak DLL tylko w UI wersji N+1, starts 1 i 2, niezmienioną bazę, trzeci start z powrotem offline do N, historię, integralność i blokadę N+1. Posprzątaj wyłącznie próbę. Dopisz wynik, rewizję i ograniczenia do docs/testy/dsk-03h.md. Bez zmian kodu, commitu i push. Odpowiedz krótko po polsku.
```
