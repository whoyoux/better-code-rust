# DSK-10b: zamykanie w trakcie pracy

17 grudnia 2026 r., MacBook M1, macOS 27.2, ciemny motyw, angielski, atrapa ACP, zsh w terminalu.

| Próba `BC_UI_CLOSING` | Wynik |
|---|---|
| `idle`: sama powłoka, ⌘W | okno zamyka się od razu, bez pytania |
| `work`: tura i `sleep` w terminalu, ⌘W, Enter | pytanie wymienia rozmowę i terminal. Enter to „Anuluj”: tura i program działają dalej |
| `work`: ⌘Q, Tab, Enter | aplikacja się zamyka, `sleep` nie zostaje |

Nie sprawdzono: okna na Windows, restartu do aktualizacji z programem w terminalu. „Zakończ” z menu Docka i wylogowanie z systemu nadal nie pytają (GPUI nie daje tam wyboru).
