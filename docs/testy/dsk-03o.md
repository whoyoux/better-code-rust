# Skrót na pulpicie Windows (DSK-03o)

15 grudnia 2026 r. Próby w CI na `windows-2025` oraz widok okna na macOS 27.2 arm64.

## Jak działa

- Instalator nadal tworzy tylko skrót w menu Start. Gdy sam uruchamia aplikację pierwszy raz, ta pyta: „Dodać skrót na pulpicie?”. Odpowiedź (także Esc) zapisuje się w `settings.json` i pytanie nie wraca. Zamknięcie okna bez odpowiedzi zostawia pytanie na następny start.
- Ta sama opcja jest w Ustawienia → Ogólne dla każdej instalacji na Windows. Kto tylko aktualizuje, nie widzi pytania. Na macOS i w wersji ZIP nie ma ani pytania, ani opcji.
- Velopack 1.2.161 nie daje aplikacji funkcji tworzenia skrótu. Skrót jest więc kopią tego z menu Start: ma ten sam cel i ikonę, bez `unsafe` i nowych zależności. `Update.exe` sam odświeża każdy skrót na pulpicie prowadzący do instalacji i usuwa go przy odinstalowaniu (sprawdzono w źródłach i próbą).
- Folder pulpitu podaje Windows, więc przekierowanie do OneDrive działa.
- Plik o tej samej nazwie, który nie prowadzi do Better Code, nie jest nadpisywany ani usuwany.
- Gdy skrótu w menu Start nie ma, aplikacja prosi o ponowne uruchomienie instalatora.

## Sprawdzone w CI

[desktop-shortcut.ps1](../../scripts/tests/desktop-shortcut.ps1) działa przy każdym budowaniu paczki Windows, na pulpicie przekierowanym do folderu ze spacją i polskimi literami: instalacja `Setup.exe`, zwykły start bez pytania, pierwszy start z zapisanym pytaniem, dodanie i usunięcie skrótu, cel i ikona, aktualizacja ze starszej wersji, odinstalowanie.

Na macOS: pytanie i opcja na zrzutach w obu językach oraz odpowiedzi Enter, Tab+Enter i Esc (`BC_UI_DESKTOP=keys`).

## Do sprawdzenia na PC właściciela

CI nie pokazuje okna ani prawdziwego OneDrive.

1. Zaktualizuj aplikację z `v0.4.0`. Pytanie nie powinno się pojawić.
2. Ustawienia → Ogólne → włącz „Skrót na pulpicie”. Na pulpicie pojawia się ikona Better Code i uruchamia aplikację.
3. Wyłącz opcję. Ikona znika.
4. Opcjonalnie: odinstaluj aplikację i zainstaluj ją z `Setup.exe`. Jeśli wcześniej nie było odpowiedzi, pytanie pojawia się raz.
5. Po odinstalowaniu ikona znika z pulpitu.
