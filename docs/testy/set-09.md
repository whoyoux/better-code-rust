# Motywy z VS Code (SET-09)

15 grudnia 2026 r., MacBook Air M1 (16 GB), macOS 27.2 arm64. Prawdziwe okno, atrapa ACP, katalogi tymczasowe. Wzorzec: VS Code 1.151.0 uruchomiony z osobnym, pustym profilem.

## Jak działa wczytywanie

Ustawienia → Wygląd → „Wczytaj motyw VS Code…”. Wybrany plik jest przeliczany na format motywów aplikacji i zapisywany jako `themes/vscode.<nazwa>.json` w katalogu konfiguracji. Motyw od razu zostaje wybrany dla swojego trybu (jasnego lub ciemnego), a okno przechodzi na ten tryb. Ponowne wczytanie motywu o tej samej nazwie zastępuje poprzedni plik.

- Obsłużone: komentarze i przecinki na końcu, `include` (do 8 plików), przezroczystość, brak części kolorów.
- Plik może mieć do 1 MB. `include` czyta tylko pliki z folderu wybranego motywu i jego podfolderów, także po rozwinięciu dowiązań.
- Brakujące kolory pochodzą najpierw z tła i tekstu samego motywu, potem z motywu bazowego aplikacji. Tekst zbyt podobny do tła jest przyciemniany lub rozjaśniany.
- Kolory składni w pliku `.tmTheme` (`tokenColors` jako ścieżka) nie są obsługiwane; aplikacja o tym mówi.

## Sprawdzone

| Próba | Wynik |
|---|---|
| Dark Modern i Light Modern obok VS Code z tym samym plikiem | Okno, pasek boczny, edytor i kolory kodu bardzo podobne |
| Dark Modern, Light Modern, One Dark Pro, Dracula, GitHub Dark i Light, Catppuccin Mocha i Latte, Tokyo Night, Nord | Na obejrzanych zrzutach czytelne. Nie każdy motyw obejrzano na każdym ekranie |
| Import z okna, potem ponowne uruchomienie | Motyw zostaje |
| Plik, który nie jest motywem (`package.json`) | Zrozumiały błąd, wygląd bez zmian |
| `BC_UI_EDIT=steps` w One Dark Pro i GitHub Light | Wszystkie kroki przeszły |
| `BC_UI_LONG=live`, 5000 tur | Przeszło |
| `BC_UI_CODE=large`, plik Rust 1,8 MB | Po dwa przebiegi przed zmianą i po niej: te same liczby (p50 6,9 ms w trakcie czytania kolorów, 12,4 ms przy pisaniu bloku) |

`BC_UI_EDIT=steps` wymaga szerokiego panelu: `BC_UI_WINDOW=1440x900 BC_UI_FILES_WIDTH=700`. Na wąskim drzewo znika po otwarciu pliku i próba staje na „question 2”.

## Różnice wobec VS Code

- nawiasy nie mają osobnych kolorów par;
- stałe i zmienne nie różnią się kolorem (VS Code poznaje je z serwera języka);
- aktywny wiersz ma tło zamiast ramki.

## Nie sprawdzono

Wyboru pliku w systemowym oknie (zrzuty podają ścieżkę przez `BC_UI_IMPORT`) oraz wyglądu na Windows. Windows sprawdza tylko CI.
