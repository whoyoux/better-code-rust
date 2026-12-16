# PNL-07: podgląd PDF

16 grudnia 2026 r., MacBook M1, macOS 27.2, ciemny motyw, angielski, dane testowe bez kont.

**Decyzja: `hayro` 0.10** (MIT lub Apache-2.0). To czysty Rust z `forbid(unsafe_code)`, bez osobnej biblioteki do podpisywania, z tekstem i hasłami na obu systemach. PDFium wymaga gotowej biblioteki C++ w paczce, a moduły systemu kodu `unsafe`.

| Sprawdzenie | Wynik |
|---|---|
| 400 stron, wersja release | otwarcie 0,05 s, skok na ostatnią stronę 0,01 s, szukanie w całym pliku 0,5 s |
| Pamięć, szczyt | 234 MB z otwartym plikiem, 131 MB bez niego. W pamięci są tylko strony z okna i sąsiednie |
| Rozmiar programu na macOS | 60,4 → 67,4 MB (czcionki zastępcze i tablice znaków) |
| Zaznaczenie myszą i ⌘C, ⌘F, zoom, Home i End | działa w oknie |
| Hasło złe i dobre | komunikat, potem otwarcie. Hasła nie ma w katalogu danych |
| Uszkodzone pliki (ucięte, zmienione bajty, treść zawierająca samą siebie) | test: aplikacja działa dalej |

Nie sprawdzono: okna na Windows, prawdziwych skanów z warstwą tekstu, pism od prawej do lewej. Grupy przezroczystości `hayro` rysuje w uproszczeniu.
