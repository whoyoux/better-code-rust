# Panel plików · PNL-15 i PNL-06

16 grudnia 2026 r. MacBook Air, Apple M1, macOS 27.2.1 arm64, GPUI. Okna uruchomione z osobnymi katalogami danych i agentów, bez sesji ACP i kont. Rewizje menu `aed5390` i `11b704f`, podglądu `cebc1f8`.

## Próby w oknie

Po kompilacji z funkcją `bc-ui/visual-test` uruchom `node scripts/tests/file-panel.cjs target/debug/better-code`. Opcjonalny drugi argument to istniejący katalog na zrzuty. Skrypt tworzy tymczasowy projekt i wysyła zdarzenia do okna GPUI.

- [Prawy przycisk, EN](panel-plikow/menu.png), [Shift+F10, PL](panel-plikow/keyboard.png), [F2, zaznaczenie bez rozszerzenia](panel-plikow/rename.png). Escape anuluje. Po Enter w wąskim panelu edytor zachował niezapisany tekst, a pod nową nazwą na dysku pozostała poprzednia treść.
- [SVG na szachownicy](panel-plikow/svg.png), [kod źródłowy](panel-plikow/source.png) i [powiększenie PNG](panel-plikow/zoom.png). Sprawdzono kółko z Ctrl i przeciągnięcie, przejście do kolejnej klatki GIF oraz szybkie otwarcie PNG i SVG. Wygrało ostatnie żądanie. Po zmianie kodu SVG trzeba zapisać plik przed powrotem do obrazu.
- Osobna próba na Macu z `BC_UI_PREVIEW=refresh`. Podmiana SVG na PNG pod tą samą nazwą bez rozszerzenia zmieniła wyświetlaną grafikę. Program sprawdza długość i czas modyfikacji co sekundę. Przy zachowaniu obu wartości można użyć ręcznego odświeżenia.
- W trzech próbach z PNG 2240 × 1502 RSS procesu w trybie debug przy otwartym obrazie i po zamknięciu wyniósł odpowiednio 157,3 → 144,0 MiB, 157,0 → 143,7 MiB oraz 156,7 → 156,9 MiB. Słaby uchwyt za każdym razem wygasł. Pomiar obejmuje całą aplikację. Nie zmierzono osobno pamięci GPU.

## Granice i zabezpieczenia

Testy obejmują kolizje, Unicode, zmianę wielkości liter, nazwy zastrzeżone na Windows, granice projektu, dowiązania i uprawnienia na Unix oraz zajęty plik na Windows. Zapisy i tworzenie korzystają z uchwytów katalogów. Zmiana nazwy używa `RENAME_EXCL` na Macu i `MoveFile` na Windows. Kosz wymaga ścieżki systemowej. Między sprawdzeniem ścieżki a wywołaniem zewnętrznego API inny proces może zmienić katalog. Nie testowano takiego wyścigu.

Przypięto `trash` 5.4.2 (MIT, autor oznaczył projekt jako nieutrzymywany). Na Macu używamy NSFileManager bez sterowania Finderem. Nie ma gwarancji funkcji „Odłóż” Findera. Windows używa RecycleItem. Aplikacja nie ponawia nieudanego przenoszenia jako trwałego usunięcia. Do ręcznego sprawdzenia na urządzeniach pozostały Kosz, przywrócenie, otwieranie programów zewnętrznych i przepływ potwierdzeń przy usuwaniu niezapisanego dokumentu.

Testy dekodowania obejmują osiem formatów, uszkodzony GIF, limity, brak rozszerzenia i SVG z odwołaniami zewnętrznymi. Limit wynosi 32 MiB danych, 8192 px na bok i 24 mln pikseli łącznie w maksymalnie 300 klatkach. SVG ma limit edytora 2 MiB. Oba mechanizmy ładowania obrazów w SVG są wyłączone, również dla osadzonych danych. Czcionka Inter pochodzi z aplikacji.

## HEIC

Na tym Macu `sips --formats` wykazał obsługę HEIC. Konwersja lokalnego PNG do HEIC i ponownie do PNG przez `sips` zachowała rozmiar 2240 × 1502. Próba dotyczy systemowego dekodera, bez zdjęcia z iPhone’a. Nie sprawdzono kodeka na Windows. Aplikacja pokazuje przycisk otwarcia w domyślnym programie. Następna próba powinna użyć ImageIO na macOS i WIC na Windows z wykryciem dostępnego kodeka, limitem pikseli przed dekodowaniem i próbką z aparatu. Bez automatycznego instalowania rozszerzeń.

## GitHub Actions

Po poprawce wąskiego widoku `11b704f` przeszły [Rust](https://github.com/whoyoux/better-code-rust/actions/runs/49846801008) i [Release builds](https://github.com/whoyoux/better-code-rust/actions/runs/49846800940). Dla `cebc1f8` również przeszły [Rust](https://github.com/whoyoux/better-code-rust/actions/runs/49852306252) i [Release builds](https://github.com/whoyoux/better-code-rust/actions/runs/49852306140) na macOS i Windows. Skrypt panelu uruchomiono w oknie Windows w CI. Zrzuty w raporcie pochodzą z Maca. Nie było ręcznej próby na komputerze właściciela z Windows ani publikacji wydania.
