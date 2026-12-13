# Wydanie v0.2.0 na MacBooku Air · 13 grudnia 2026

Paczka `better-code-0.2.0-aarch64-apple-darwin.zip` z GitHub Releases (`68ab7ab`). MacBookAir10,1, Apple M1, 16 GB, macOS 27.2.1 (26B131), tryb ciemny systemu. Dane rozmów w osobnym `BETTER_CODE_DATA_DIR`, adaptery ze wspólnego `agents/v1`. Pobranie przez `gh` z ręcznie ustawioną kwarantanną, uruchomienie przez `open`.

| Obszar | Wynik |
|---|---|
| Suma SHA-256, podpis, notaryzacja | OK. Developer ID, hardened runtime, `stapler validate` OK, `spctl`: `accepted, source=Notarized Developer ID`. W paczce `README.txt`, `MACOS.txt`, `LICENSE-Inter.txt`. |
| Pierwsze uruchomienie | Tylko standardowe pytanie o plik pobrany z internetu. Logo B3 w pasku tytułu. |
| Czcionki | Interfejs: systemowy SF (nie Inter). Kod: Menlo. SF Mono nie jest dostępne po nazwie (`NSFontManager`). Zgodne z T3 Code. |
| Dostawcy | Claude 0.117.1, Codex 2.14.1, Kilo 7.8.32: „Gotowy · Zalogowano”. Node v26.15.0 wykryty przy minimalnym `PATH`. „Sprawdź ponownie” działa. |
| Modele | Listy trzech dostawców i wyszukiwanie działają. |
| Odpowiedź | Claude (Haiku 5.5) i Kilo (darmowy model) OK. Codex: limit konta, bez odpowiedzi. |
| Stop | OK (Claude). |
| Restart | Rozmowy i model wracają. Motyw nie (zawsze ciemny). |
| Stabilność | Bez zawieszeń i raportów awarii. CPU ok. 42% w trakcie strumieniowania, ok. 1% po Stop, pamięć ok. 140 MB. Brak osieroconych procesów adapterów. |

## Błędy

1. **P1** Cmd+Q, Cmd+H, Cmd+M i Cmd+W nie działają. Menu aplikacji jest puste, brak menu Edycja i Okno.
2. **P2** Limit konta Codex pokazany jako błąd połączenia: komunikat zdublowany, podpowiedź „Sprawdź logowanie”, stan „Rozłączono”.
3. **P2** Motyw nie jest zapamiętywany ani brany z systemu (`theme::apply(true, cx)` przy starcie).
4. **P3** Ekran Dostawców: tekst „Starsza, wspólna instalacja…” nie zawija się i jest ucięty.
5. **P3** Po restarcie stara rozmowa pokazuje id modelu („haiku”) zamiast nazwy.

Nie sprawdzono: pobrania z przeglądarki i dwukliku w Finderze, domyślnego katalogu danych, instalacji adaptera z ekranu, odpowiedzi Codex, logowania i wylogowania, zgód na narzędzia, schowka, ikony w Docku, stanu „Brak Node.js”.
