# GIT-11 · edycja plików

15 grudnia 2026 r., MacBook Air M1 (16 GB), macOS 27.2 arm64. Próby w prawdziwym oknie, na atrapie ACP, w katalogach tymczasowych. Scenariusz: [`BC_UI_EDIT`](../../crates/bc-ui/src/visual/edit.rs).

## Zachowanie (`BC_UI_EDIT=steps`)

Pisanie, skróty, kliknięcia w tekst i w drzewo to zdarzenia klawiatury i myszy wysłane do okna. Wszystkie kroki przeszły:

- pisanie, cofanie i przywracanie; znak niezapisanych zmian znika po powrocie do zapisanego tekstu;
- wyszukiwanie (⌘F) i powrót do edycji;
- ⌘S zapisuje plik z tym samym BOM i końcami wierszy CRLF;
- plik bez niezapisanych zmian nadąża za dyskiem, a kursor zostaje przy swoim tekście;
- zmiana w trakcie tury agenta, zmiana z innego programu i usunięcie pliku dają konflikt; ⌘S niczego wtedy nie nadpisuje; „Wczytaj z dysku” można cofnąć; „Zapisz moją wersję” zapisuje;
- pytanie Zapisz / Odrzuć / Anuluj przed innym plikiem, nową rozmową, zamknięciem okna (⌘W) i aplikacji (⌘Q), także gdy panel jest ukryty; nieudany zapis pokazuje panel i przerywa wyjście.

Przyciski konfliktu wywołano metodami, nie myszą. Pytanie obsłużono klawiaturą.

Próba wykryła dwa błędy, poprawione przed commitem: Enter na przycisku „Odrzuć” zapisywał plik, a po ukryciu panelu z kursorem w edytorze nie działały skróty.

Testy jednostkowe zapisu (`bc-platform`, moduł `files`): konflikt, nieudany zapis bez śladu po pliku obok, uprawnienia, dowiązania, BOM, końce wierszy, na macOS także atrybuty rozszerzone. Testy kolorów porównują 300 losowych zmian z czytaniem całości od nowa.

## Duży plik (`BC_UI_EDIT=large`, release)

Plik Rust 2 MB, ok. 40 tys. wierszy. Liczby z jednego przebiegu: obsługa zdarzenia, układ i przygotowanie klatki na wątku okna, bez karty graficznej. Granica płynności przy 60 Hz to 16,7 ms.

| Próba | p50 | p95 | Najdłużej |
|---|---|---|---|
| Klatki w trakcie czytania kolorów | 3,9 ms | 4,1 ms | 11,1 ms |
| Pisanie na początku pliku | 5,4 ms | 5,8 ms | 10,6 ms |
| Pisanie w środku pliku | 4,1 ms | 4,4 ms | 7,9 ms |
| Otwieranie i zamykanie komentarza nad całym plikiem | 5,0 ms | 8,2 ms | 11,0 ms |
| Cofanie | 4,0 ms | 6,6 ms | 8,1 ms |

- Najdłuższa przerwa przy otwieraniu pliku: 16,7 ms. Pokazanie konfliktu: 9,3 ms, jego różnic: 6,6 ms. Zapis zajął wątek okna na 8,6 ms, a w całości trwał 25 ms.
- Po zwykłej zmianie kolory są gotowe od razu. Otwarcie komentarza na początku pliku zmienia znaczenie wszystkiego poniżej i wymaga ok. 6 s czytania w tle; do tego czasu zostają stare kolory.
- Pamięć: 150–157 MiB.
- Klatka z otwartym plikiem 2 MB kosztuje ok. 3 ms więcej niż w dawnym podglądzie (0,6 ms). Dlatego przy jednocześnie otwartym takim pliku blok dopisywany do 47 KB ma p50 10,0 ms zamiast 5,8 ms, zmiana motywu najdłużej 17,9 ms (1 klatka z 10 ponad 16,7 ms), a cztery bloki po 44 KB naraz 25,4 ms (9 klatek z 400).

Powtórzone starsze próby: `BC_UI_EDGE=drag` (najdłuższa klatka 4,9 ms), `BC_UI_CODE=large` (wyżej) i `BC_UI_LONG=live` na 5000 tur przeszły.

## Zrzuty

Konflikt i pytanie po polsku, różnice i pytanie po angielsku, w jasnym i ciemnym motywie (nie każda kombinacja), na panelu 700 i 400 px.

## Ograniczenia i czego nie sprawdzono

- Zakończenie z Docka, wylogowanie i zamknięcie systemu nie pytają o niezapisany tekst: GPUI nie daje na to miejsca bez kodu `unsafe`. Zadanie GIT-11b.
- Nie sprawdzono kliknięcia czerwonego przycisku okna, prawdziwej klawiatury, myszy, polskich znaków z systemowej metody wpisywania ani menu pod prawym przyciskiem.
- Windows: tylko CI. Nowy plik dostaje uprawnienia folderu, a twarde dowiązanie zostaje przerwane.
- Wyszukiwanie nie ma zamiany, bo jej przyciski w GPUI Kit są tylko po angielsku.
- Jeden otwarty plik naraz, bez kart.
