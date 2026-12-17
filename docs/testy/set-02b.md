# SET-02b: ustawienia ze schematem

17 grudnia 2026 r., MacBook M1, macOS 27.2, ciemny motyw, angielski, osobny katalog danych.

| Sprawdzenie | Wynik |
|---|---|
| Start z `updates.mode: "daily"` i motywem Catppuccin | motyw działa, nad rozmową komunikat `settings.json: updates.mode: …` z listą wartości |
| Folder ustawień po starcie | `settings.schema.json` i `theme.schema.json`. `settings.json` użytkownika bez zmian |
| Testy | Ścieżka każdego błędnego pola, nieznane pola zostają przy zapisie, uszkodzony plik nie jest nadpisywany, schemat zna wszystkie tokeny i wbudowane motywy |

Nie sprawdzono: podpowiedzi w prawdziwym VS Code lub Zed ani zgodności schematu w osobnym walidatorze.
