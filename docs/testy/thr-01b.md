# THR-01b: zaufanie do folderu

17 grudnia 2026 r., MacBook M1, macOS 27.2, ciemny motyw, angielski, atrapa ACP, folder tymczasowy z Git.

| Sprawdzenie | Wynik |
|---|---|
| `BC_UI_TRUST=ask` w oknie | Wysłanie wiadomości i ⌘J pytają. Po „Tylko przeglądaj pliki” i Esc nic nie startuje, a tekst wiadomości zostaje. Po zgodzie ta sama wiadomość idzie do agenta |
| `BC_UI_TRUST=known`, te same dane po restarcie | bez pytania, agent odpowiada |
| Test silnika aplikacji (`bc-app/tests/trust.rs`) | Przed zgodą odmowa dla Claude, Codex, Kilo, terminala, serwera języka i Git. Listę plików można czytać. Zgoda dla folderu wyżej nie obejmuje podfolderu |
| Migracja 21 → 22 | foldery dotychczasowych rozmów są zaufane |

Nie sprawdzono: okna na Windows, zgody z przycisku w panelu plików kliknięciem, prawdziwych agentów.
