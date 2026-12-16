# PNL-02 · terminal

Rewizja `40bdd85`, 16 grudnia 2026 r. MacBook Air M1, macOS, Metal, zsh, ciemny motyw, angielski.

| Próba | Wynik |
|---|---|
| `BC_UI_TERMINAL` w prawdziwym oknie | ⌘J otwiera powłokę w folderze rozmowy. Pytanie `read` z odpowiedzią „Grüße 漢字”, kopiowanie ⌘A ⌘C, wklejenie ⌘V, 16 kolorów motywu, ramka ze znaków bez przerw, Ctrl+C, ukrycie i powrót do tej samej powłoki. `exit` zamyka panel. Zrzut obejrzany. |
| Test w `/bin/sh` | Unicode w obie strony, zmiana na 61 × 12 widoczna w `stty size`. Po zamknięciu nie działa ani powłoka, ani `nohup sleep`, ani program ignorujący SIGHUP. |
| Historia | 40 kolumn: 5000 wierszy. 400 kolumn: mniej, w granicy 8 MiB. |
| ConPTY | Osobny test (`cmd.exe`, zmiana rozmiaru, koniec programu po zamknięciu, kod wyjścia) działa tylko w CI na Windows. |

Nie sprawdzono: okna na Windows, PowerShell na urządzeniu, IME, klików myszy w programach (wysyłamy im tylko kółko), prawdziwego zaznaczania myszą.
