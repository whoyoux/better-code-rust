# AGT-30b · 17 grudnia 2026

- macOS, atrapa ACP w pamięci, katalogi tymczasowe, bez kont i prawdziwych agentów.
- Test wstrzykuje niezapisany tekst do bufora silnika i czyta jego drugą linię przez ACP. Bez próby pisania w oknie.
- Zapis odrzucony przy niezapisanej edycji, po obcej zmianie na dysku i poza projektem. Po ponownym odczycie zapis działa.
- Polecenie Node.js zwróciło kod 0 i ostatnie 3 bajty. Zwolniony identyfikator nie działa.
- Zatrzymanie działa podczas oczekiwania na koniec. Po zamknięciu sesji sprawdzono zniknięcie procesu po PID.
- Pełne sprawdzenie lokalne przeszło, w tym Clippy, testy workspace, instalator, xtask test-release i kompilacja prób.
- Bez okna Windows. Ograniczenie katalogu roboczego nie izoluje programów od systemu.
