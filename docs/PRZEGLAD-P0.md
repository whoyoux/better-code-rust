# Przegląd pozycji P0

Porównanie [planu](T3-FUNKCJE-I-ARCHITEKTURA-RUST.md) z kodem na rewizji `5953c10`, 16 grudnia 2026 r. (zadanie M1). To przegląd kodu i testów. Próby na urządzeniach opisują raporty w [testy/](testy/).

**Wynik.** Z 57 pozycji P0 47 działa w zakresie P0, a 10 działa częściowo. Braki są wolnymi zadaniami w [stanie prac](STAN-PRAC.md#zadania-do-przekazania-równolegle). AGT-10 i TML-12 mają w P0 tylko zgody, więc pytania agenta (AGT-10b) są osobnym zadaniem.

| Pozycja | Stan | Kod | Brakuje |
|---|---|---|---|
| AGT-01, AGT-02 · kontrakt i możliwości | Gotowe | [bc-engine](../crates/bc-engine/src/lib.rs) | |
| AGT-03, AGT-04, AGT-29 · Claude, Codex, Kilo Code | Gotowe | [profile](../crates/bc-agent/src/lib.rs), [instalacja](../crates/bc-platform/src/providers.rs) | |
| AGT-05 · wspólny adapter ACP | Gotowe | [bc-agent](../crates/bc-agent/src/lib.rs) | Własna komenda agenta to AGT-06 (P1). |
| AGT-07, AGT-08, AGT-09 · model, rozumowanie, tryb | Gotowe | [options.rs](../crates/bc-agent/src/options.rs) | |
| AGT-10 · prośby agenta | Gotowe dla zgód | [tools.rs](../crates/bc-engine/src/tools.rs) | Pytania agenta: AGT-10b. |
| AGT-11 · fazy startu | Gotowe | [bc-ui](../crates/bc-ui/src/lib.rs) | |
| AGT-12 · kontynuacja po restarcie | Gotowe | [bc-agent](../crates/bc-agent/src/lib.rs), [pump.rs](../crates/bc-engine/src/pump.rs) | |
| AGT-14 · przerwanie tury | Gotowe | [bc-agent](../crates/bc-agent/src/lib.rs) | Po 10 s bez potwierdzenia sesja i jej procesy są zamykane. |
| AGT-22 · instalacja agentów | Gotowe | [native.rs](../crates/bc-platform/src/native.rs), [providers.rs](../crates/bc-platform/src/providers.rs) | Nowe wersje: PRV-09a/b. |
| AGT-26 · nagrane próbki protokołu | Częściowo | [testy](../crates/bc-agent/tests/stdio.rs) na ręcznie pisanych wiadomościach | Oczyszczone nagrania trzech agentów: AGT-26b. |
| AGT-30 · pliki i terminal dla agenta | Częściowo | Zgody w [bc-agent](../crates/bc-agent/src/lib.rs) | `fs/*` i `terminal/*`: AGT-30b. Nie deklarujemy ich, więc agenci robią to sami. |
| AGT-31, PRV-05, PRV-06 · logowanie | Gotowe | [auth.rs](../crates/bc-agent/src/auth.rs) | |
| THR-01 · otwarcie projektu | Gotowe | [bc-ui](../crates/bc-ui/src/lib.rs), kolumna `threads.project` w [bc-store](../crates/bc-store/src/lib.rs) | Zaufanie do folderu: [trust.rs](../crates/bc-engine/src/trust.rs). |
| TML-01 · długie rozmowy | Gotowe | [timeline.rs](../crates/bc-ui/src/timeline.rs) | |
| TML-02 · scalanie tekstu | Gotowe | [bc-ui](../crates/bc-ui/src/lib.rs) | Okno bierze naraz wszystko, co czeka, bez stałych 16 ms. Zapis do bazy co 500 ms. |
| TML-03, TML-04 · Markdown i kod | Gotowe | [code.rs](../crates/bc-ui/src/code.rs) | |
| TML-06 · uzasadnienie | Gotowe | [activity.rs](../crates/bc-ui/src/activity.rs) | |
| TML-07, TML-09, TML-10 · narzędzia i różnice | Gotowe | [activity.rs](../crates/bc-ui/src/activity.rs), [transcript.rs](../crates/bc-agent/src/transcript.rs) | |
| TML-08 · wyjście polecenia na żywo | Gotowe | [transcript.rs](../crates/bc-agent/src/transcript.rs) | Wyjście przysyła agent. Zapisujemy najwyżej 16 KiB z bloku. |
| TML-12 · karty zgód | Gotowe | [activity.rs](../crates/bc-ui/src/activity.rs) | |
| CMP-01 · pole wiadomości | Częściowo | [view.rs](../crates/bc-ui/src/view.rs) | Limit 120 tys. znaków: CMP-01b. |
| CMP-04 · załączniki | Gotowe | [attachments.rs](../crates/bc-ui/src/attachments.rs) | |
| CMP-06 · pasek pod wiadomością | Częściowo | [view.rs](../crates/bc-ui/src/view.rs) | Gałąź jest tylko w panelu plików: CMP-06b. |
| CMP-07 · kolejka | Gotowe | [queue.rs](../crates/bc-ui/src/queue.rs) | |
| GIT-01 · stan Git | Gotowe | [git](../crates/bc-platform/src/git/mod.rs), [changes.rs](../crates/bc-ui/src/changes.rs) | Odświeżanie co pewien czas i po turze zamiast obserwatora plików. |
| GIT-11 · edytor plików | Gotowe | [editor.rs](../crates/bc-ui/src/editor.rs) | |
| PNL-01, PNL-05 · panel i pliki | Gotowe | [files.rs](../crates/bc-ui/src/files.rs) | Układ M1: pliki i zmiany obok rozmowy, terminal pod nią. |
| SET-01 · warstwy ustawień | Częściowo | [themes.rs](../crates/bc-app/src/themes.rs) | Ustawienia projektu: SET-01b. |
| SET-02 · schemat ustawień | Częściowo | [themes.rs](../crates/bc-app/src/themes.rs) | Schemat i wersja pliku: SET-02b. |
| SET-03 · przeładowanie na żywo | Częściowo | Przycisk „Wczytaj ponownie” w [settings.rs](../crates/bc-ui/src/settings.rs) | Obserwator plików: SET-03c. |
| SET-08, SET-14, SET-15, SET-16, SET-19 · motywy | Gotowe | [bc-theme](../crates/bc-theme/src/lib.rs), [theme.rs](../crates/bc-ui/src/theme.rs) | Przeładowanie na żywo razem z SET-03c. |
| SET-17 · schemat motywu i błędy | Częściowo | [schema.rs](../crates/bc-theme/src/schema.rs), [store.rs](../crates/bc-theme/src/store.rs) | Schematu nie ma w folderze ustawień: SET-02b. |
| SET-13 · język | Gotowe | [bc-i18n](../crates/bc-i18n/src/lib.rs) | |
| DSK-03 · aktualizacje | Gotowe | [bc-update](../crates/bc-update/src/lib.rs), [updates](../crates/bc-platform/src/updates/mod.rs) | |
| DSK-05 · wykrywanie agentów | Gotowe | [node.rs](../crates/bc-platform/src/node.rs) | Claude i Kilo Code nie potrzebują Node.js. Dla Codex ścieżkę wybiera aplikacja, bez czytania plików powłoki. |
| DSK-10 · zamykanie i procesy | Gotowe | [providers.rs](../crates/bc-platform/src/providers.rs), [main.rs](../crates/bc-app/src/main.rs) | Pytanie w trakcie pracy: [closing.rs](../crates/bc-ui/src/closing.rs). |
| DIA-01 · logi | Gotowe | [logs.rs](../crates/bc-app/src/logs.rs) | |
| DIA-04 · migracje | Gotowe | [bc-store](../crates/bc-store/src/lib.rs) | |
| PRV-01, PRV-02, PRV-03, PRV-04 · dostawcy | Gotowe | [settings.rs](../crates/bc-ui/src/settings.rs), [providers.rs](../crates/bc-engine/src/providers.rs) | |
