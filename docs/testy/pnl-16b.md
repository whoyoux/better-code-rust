# PNL-16b · uzupełnianie, argumenty, użycia, poprawki, zmiana nazwy

16 grudnia 2026 r., MacBook Air M1 (16 GB), macOS 27.2 arm64. Prawdziwy serwer TypeScript 7.0.2, katalogi tymczasowe, bez kont i agentów.

## W oknie (`BC_UI_HINTS=write`)

Zdarzenia klawiatury wysłane do prawdziwego okna, projekt z trzema plikami. Wszystkie kroki przeszły:

- propozycje podczas pisania, za polską literą i emoji; następna litera od razu usuwa starą listę;
- Tab i Enter wybierają propozycję, a import dopisuje się na górze pliku;
- Ctrl+Spacja w argumencie funkcji, nad wierszem podpowiedź z bieżącym argumentem; Escape zamyka najpierw listę, potem podpowiedź;
- Shift+F12: sześć użyć w trzech plikach, także z niezapisanego tekstu; przejście do użycia i powrót;
- ⌘+. dopisuje brakujący import;
- F2 w miejscu użycia zmienia nazwę także tam, skąd ją zaimportowano; podgląd trzech plików; Escape niczego nie zmienia;
- plik zmieniony na dysku po pokazaniu podglądu: odmowa, żaden plik się nie zmienia;
- zmiana w trzech plikach zachowuje końce wierszy Windows. Plik z niezapisanym tekstem zostaje niezapisany, a zapisany zostaje zapisany;
- „Cofnij” przywraca wszystkie trzy pliki.

Zrzuty: [angielski, ciemny](pnl-16b/en.png), [polski, jasny](pnl-16b/pl.png). Przejście do użycia i „Cofnij” uruchomiono metodą, a nie kliknięciem.

Powtórzono też `BC_UI_HINTS=steps` (PNL-16a) i `BC_UI_EDIT=steps` (GIT-11). Obie próby przeszły.

## Pisanie w dużym pliku (`BC_UI_HINTS=large`, release)

Plik TypeScript 1,2 MB, 20 tys. wierszy, propozycje po każdej literze:

| Próba | Klatki | p50 | p95 | Najdłużej | Ponad 16,7 ms |
|---|---|---|---|---|---|
| Na początku pliku | 456 | 3,3 ms | 4,2 ms | 7,0 ms | 0 |
| W środku pliku | 456 | 2,4 ms | 2,9 ms | 3,3 ms | 0 |

## Testy

- Atrapa LSP: litera wpisana przed odpowiedzią unieważnia propozycje, dane propozycji wracają do serwera, odmowa zmiany nazwy.
- Zapis wielu plików (`replace_all`, prawdziwe pliki): wszystkie albo żaden. Gdy inny program zmieni drugi plik w ostatniej chwili, pierwszy dostaje poprzedni tekst, a cudzy tekst zostaje.
- Kolejność propozycji, dwie takie same nazwy z dwóch modułów, argument w etykiecie, zmiany zachodzące na siebie i dotyczące innego tekstu.
- `language_probe` sprawdza propozycję z importem i zmianę nazwy w dwóch plikach. W CI działa bez Node.js na macOS i Windows.

## Błędy znalezione w próbach i poprawione

- Enter w liście poprawek wstawiał też nowy wiersz, bo GPUI Kit przepuszczał klawisz dalej.
- Lista zawierała nazwy z luźno rozrzuconymi literami. Teraz pojawiają się tylko, gdy nie ma lepszych.

## Ograniczenia

- TypeScript 7.0.2 podaje w praktyce tylko poprawki importów. Więcej pojawi się z nowszym serwerem.
- Opis ma pierwsze 12 propozycji. Pozostałe pokazują samą nazwę i moduł.
- Serwer może zmieniać tylko tekst. Zmiana, która tworzy lub przenosi pliki albo wychodzi poza projekt, jest odrzucana.
- „Cofnij” działa, dopóki wszystkie zmienione pliki mają tekst po zmianie.

## Nie sprawdzono

- Okna aplikacji na komputerze z Windows.
