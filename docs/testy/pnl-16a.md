# PNL-16a · typ po najechaniu, błędy, przejście do definicji

16 grudnia 2026 r., MacBook Air M1 (16 GB), macOS 27.2 arm64. Prawdziwy serwer TypeScript 7.0.2 pobrany z wydania na GitHubie, katalogi tymczasowe, bez kont i agentów. Wybór serwera: [decyzja](../LANGUAGE-SERVERY.md).

## W oknie (`BC_UI_HINTS=steps`)

Zdarzenia myszy i klawiatury wysłane do prawdziwego okna. Wszystkie kroki przeszły:

- typ po najechaniu na nazwę za polskimi literami i emoji;
- błąd i ostrzeżenie: podkreślenie, liczba w nagłówku, treść razem z typem w jednym dymku, po polsku i angielsku;
- poprawka w niezapisanym tekście usuwa błąd, cofnięcie go przywraca;
- ⌘ + klik otwiera definicję w innym pliku i zaznacza nazwę, Ctrl+- wraca do poprzedniego pliku;
- F12 otwiera bibliotekę standardową tylko do odczytu, przewiniętą do definicji, a pisanie jej nie zmienia;
- ukrycie panelu kończy serwer, pokazanie go przywraca; wyłącznik w Ustawieniach usuwa podpowiedzi od razu.

Scenariusz sprawdzono też od pobrania serwera (`BC_UI_HINTS=installed` z pustym folderem). Instalację uruchomiono metodą, a nie kliknięciem przycisku.

Zrzuty: [angielski, ciemny](pnl-16a/en.png), [polski, jasny](pnl-16a/pl.png). W widoku awarii stan serwera ustawiono ręcznie. Samą awarię sprawdzają testy na atrapie.

## Serwer bez Node.js (`language_probe`, `scripts/tests/without-node.sh`)

Środowisko bez Node.js i npm, z własnym `HOME`:

- instalacja z kontrolą sumy: 1,3 s;
- typ z tekstu, którego nie ma na dysku, import z innego pliku, także niezapisanego, definicja w projekcie i w bibliotece;
- w `HOME` nie powstał żaden plik, więc serwer nie pobrał typów przez npm;
- po zamknięciu projektu proces zakończył się po 29 ms.

Repozytorium zod, plik `schemas.ts`: pierwszy typ 78 ms, pierwsze błędy 351 ms, typ po każdej zmianie: mediana 5 ms, najdłużej 19 ms. Pamięć serwera 313 MB, jeden proces.

## Pisanie w dużym pliku (`BC_UI_HINTS=large`, release)

Plik TypeScript 1,2 MB, 20 tys. wierszy, serwer włączony, błędy pojawiają się w trakcie pisania:

| Próba | Klatki | p50 | p95 | Najdłużej | Ponad 16,7 ms |
|---|---|---|---|---|---|
| Na początku pliku | 456 | 3,8 ms | 4,6 ms | 7,0 ms | 0 |
| W środku pliku | 456 | 3,0 ms | 3,8 ms | 4,4 ms | 0 |

## Testy na atrapie LSP (`bc-platform`, moduł `lsp`)

Kolejność zmian, polskie litery i emoji, spóźniona odpowiedź, anulowanie, awaria z powrotem do bieżącego tekstu, limit ponownych startów, zawieszony serwer, zwykłe zamknięcie i zakończenie siłą. Rozpakowanie paczki `.tgz` odrzuca ścieżki poza folderem i dowiązania.

## Błędy znalezione w próbach i poprawione

- Pytanie o jeden plik nie wysyłało najpierw niezapisanego tekstu innego otwartego pliku.
- Plik biblioteki dało się edytować, bo element edytora przy każdym rysowaniu znosił tryb odczytu.

## Nie sprawdzono

- Okna aplikacji na komputerze z Windows. CI uruchamia tam serwer bez Node.js i testy.
- Instalacji na Macu z procesorem Intel i na Windows ARM64.
- Linuksa: nie ma tam wpisanego archiwum i podpowiedzi są ukryte.
