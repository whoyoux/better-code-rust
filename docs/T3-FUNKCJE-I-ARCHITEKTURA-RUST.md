# better-code-rust · plan produktu i architektura

**Aktualizacja 12 grudnia 2026 r.** · Rust 2024 i GPUI Kit · aplikacja lokalna na Windows, macOS i Linux

Pierwsze wydanie ma pozwalać na codzienną pracę z **Claude Code, Codex i Kilo Code przez ACP** na każdym z trzech systemów. Użytkownik może zmieniać wygląd aplikacji bez kompilacji, przeglądać pliki, edytować je i kontrolować zmiany w Git. Wiele projektów i wątków może być otwartych jednocześnie. Dostęp zdalny i współdzielenie serwera pozostają poza zakresem.

**Status dokumentu.** To projekt rozwiązania i lista warunków odbioru. Oznaczenie „PoC” odnosi się do osobnego repozytorium `better-code-rust-poc`. W tym repozytorium bieżący stan kodu opisuje [README](../README.md). Żadna pozycja w katalogu nie jest sama w sobie dowodem wdrożenia ani pomyślnego testu.

[Decyzje](#decyzje) · [Katalog](#katalog) · [Architektura](#architektura) · [Systemy](#platformy) · [Aktualizacje](#aktualizacje) · [ACP](#acp) · [Motywy](#motywy) · [Migracja PoC](#poc) · [Plan prac](#plan) · [Testy](#testy) · [Źródła](#zrodla)

## 0. Jak korzystać z planu

Przed przejęciem zadania sprawdź [stan etapów, rewizje i zakresy pracy równoległej](STAN-PRAC.md).

- Przy projektowaniu zacznij od §1, §6 i §9. Przy zadaniu wybierz stały identyfikator z §4 i scenariusz odbioru z §10.
- Katalog powstał na podstawie [T3 Code w rewizji 7b8f7bb9](https://github.com/pingdotgg/t3code/tree/7b8f7bb9a39d253039b16cc0f9410ccc8bddf302), prototypu oraz własnych wymagań. Obejmuje również elementy techniczne i rozszerzenia, np. dziedziczenie motywów. To nie jest oficjalny licznik funkcji T3.
- **P0** oznacza zakres wymagany najpóźniej w M1. **P1** obejmuje kolejne usprawnienia codziennej pracy, **P2** dalszy rozwój, **P3** pomysły do oceny. **N/D** wyłącza pozycję z realizacji. Gdy wiersz obejmuje kilka etapów, obowiązuje podany w nim zakres minimalny i kryterium z §9.
- Kolumna „Moduł” wskazuje właściciela odpowiedzialności. Zapis `bc-ui/chat` oznacza moduł `chat` pakietu `bc-ui`. Nazwy docelowe nie wymagają tworzenia pustych bibliotek.

<a id="decyzje"></a>

## 1. Decyzje po przeglądzie

| Decyzja | Powód i konsekwencja |
|---|---|
| Jeden proces aplikacji z modułami i osobnymi procesami agentów | GPUI rysuje okna na głównym wątku. Silnik zarządza kolejkami, procesami i historią. Do zwykłej pracy nie trzeba nasłuchującego serwera. |
| Najpierw działający przepływ od okna do agenta | Przed migracją całego PoC sprawdzamy uruchomienie, logowanie i anulowanie na wszystkich systemach. Najdroższe błędy są na granicach tych integracji. |
| Mały rdzeń w Rust i interfejsy definiowane po stronie silnika | Widoki, adapter ACP, SQLite i obsługa systemu zależą od kontraktów aplikacji. Implementacje wybiera `bc-app`. Dodanie agenta lub nowego panelu nie wymusza zmiany modelu wątku. |
| SQLite przechowuje stan, kolejkę operacji i potwierdzenia | Skrócony dziennik służy do synchronizacji. Odbudowa po awarii opiera się na trwałych tabelach, migracjach i kopii. Ponowienie promptu wymaga decyzji użytkownika, jeśli proces mógł go już przyjąć. |
| Trzy profile i jeden adapter ACP v1 | Dostępne funkcje wynikają z negocjacji, konfiguracji sesji i lokalnej polityki. Wersję v2 Preview sprawdzamy osobno. Wspólny interfejs nie obiecuje identycznych funkcji u każdego agenta. |
| Jeden model otwartego dokumentu dla edytora, narzędzi i obserwatora plików | Zapis wykrywa konflikt z dyskiem, chroni niezapisane zmiany i zachowuje końce linii. Zmiany niezależnych procesów wykrywamy również poza ACP. |
| Warstwa systemowa, testy natywne i opcjonalny WebView | Czat, zgody, pliki, Git i motywy działają bez komponentu przeglądarki. Na natywnym Waylandzie wymagamy użytecznego widoku zastępczego HTML. |
| Aktualizacje aplikacji z GitHub Releases od pierwszego wydania | Klient pobiera pakiet w tle. Instalator podmienia program po bezpiecznym wyjściu. Pierwsza publiczna wersja musi już umieć odebrać następną. |
| Motyw jako wersjonowane dane, oddzielone od renderowania | Użytkownik może wybrać bazę i zmienić jeden kolor. Aplikacja zachowuje ostatni prawidłowy wygląd po błędzie pliku. |
| Rozszerzenia rejestrowane w kodzie | Panele, akcje, narzędzia MCP i widoki wyników mają własne rejestry. Zewnętrzni agenci i serwery używają protokołów. Nie utrzymujemy ABI wtyczek Rust. |

### Co poprawiono względem pierwszej wersji

- W [opisie architektury T3](https://github.com/pingdotgg/t3code/blob/7b8f7bb9a39d253039b16cc0f9410ccc8bddf302/docs/internals/01_architecture.md#L32-L47) dziennik ma ograniczoną historię. Usuwamy obietnicę odbudowy całej bazy i automatycznego cofania z takiego dziennika. [Kolejka T3](https://github.com/pingdotgg/t3code/blob/7b8f7bb9a39d253039b16cc0f9410ccc8bddf302/apps/server/src/orchestration-v2/EffectOutbox.ts#L150-L174) też rozróżnia operacje według sposobu odzyskiwania.
- Trzymanie wyłącznego `&mut session` przez czas odpowiedzi mogło blokować zgodę i Stop. Teraz obsługa połączenia, polecenia sterujące i zapis historii mają osobne zadania.
- Wykrywanie instalacji, dostępność konta, możliwości sesji i uprawnienia do projektu to cztery osobne informacje. Sam wpis w rejestrze nie potwierdza działania agenta.
- Uzupełniono różnice systemowe, alternatywę dla WebView, migracje, lokalne zaufanie do projektu, kontrolę powtórzeń i ochronę niezapisanych plików. Ujednolicono przypisanie funkcji do modułów i etapów.

## 2. Co wykorzystujemy z T3 Code i Zeda

| Obszar | Wzorzec źródłowy | Zastosowanie w better-code-rust |
|---|---|---|
| Przepływ danych | T3 rozdziela klienta, usługi i transport | Typowane polecenia, odczyty i subskrypcje w jednym procesie. Bez WebSocketu między oknem a silnikiem. |
| Decyzje i zapis | `Orchestrator`, `EventSink`, `EffectWorker` | Czyste reguły, transakcja lokalna i osobne wykonanie operacji zewnętrznych. |
| Agenci | `ProviderAdapterV2` w T3, profile ACP i adaptery natywne | Wspólny język zdarzeń. W M1 każdy z trzech agentów działa przez ACP. Numer kontraktu T3 i wersja protokołu ACP są niezależne. |
| Duże wątki | Stronicowanie historii, grupowanie fragmentów tekstu, osobny strumień poleceń | Wirtualizowana lista, ograniczone bufory i dane ładowane na żądanie. |
| Układ | Panele, zakładki, akcje i konteksty klawiszy w Zedzie | Każdy moduł rejestruje widoki. Układy Czat i Kod korzystają z tych samych dokumentów. |
| Git | Lokalne punkty przywracania w osobnych referencjach | Tymczasowy indeks, ograniczony zakres plików, kontrola współbieżności dla danego katalogu roboczego. |
| Narzędzia | T3 udostępnia usługi przez MCP | Interfejs użytkownika i MCP korzystają z tych samych operacji. Tożsamość wywołującego i zakres dostępu ustala silnik. |

<a id="katalog"></a>

## 3. Inwentaryzacja i priorytety

| Obszar | Prefiks | Funkcji | P0 | P1 | P2 | P3 | N/D |
|---|---|---:|---:|---:|---:|---:|---:|
| A. Agenci i integracje | AGT | 34 | 17 | 10 | 5 | 2 | 0 |
| B. Wątki, projekty, nawigacja | THR | 26 | 1 | 11 | 11 | 3 | 0 |
| C. Oś czasu (renderowanie odpowiedzi) | TML | 20 | 10 | 7 | 1 | 2 | 0 |
| D. Edytor wiadomości | CMP | 22 | 4 | 7 | 8 | 3 | 0 |
| E. Git, worktree, checkpointy, diff | GIT | 18 | 2 | 7 | 6 | 3 | 0 |
| F. Hosting kodu (PR, CI, issues) | SCM | 8 | 0 | 0 | 2 | 6 | 0 |
| G. Panele (terminal, pliki, przeglądarka) | PNL | 17 | 2 | 6 | 4 | 5 | 0 |
| H. Narzędzia dla agentów, HTML | TOOL | 15 | 0 | 4 | 4 | 7 | 0 |
| I. Serwery MCP i skille | MCP | 7 | 0 | 2 | 4 | 1 | 0 |
| J. Ustawienia, skróty, wygląd (w tym motywy) | SET | 22 | 9 | 6 | 3 | 3 | 1 |
| K. Zużycie i koszty | USG | 5 | 0 | 1 | 3 | 1 | 0 |
| L. Głos | VOI | 3 | 0 | 0 | 0 | 3 | 0 |
| M. Automatyzacje | AUT | 4 | 0 | 0 | 1 | 3 | 0 |
| N. Sekrety | SEC | 3 | 0 | 1 | 1 | 1 | 0 |
| O. Powłoka desktop | DSK | 10 | 3 | 2 | 3 | 2 | 0 |
| P. Diagnostyka i utrzymanie | DIA | 6 | 2 | 1 | 2 | 1 | 0 |
| **Razem w katalogu** | | **220** | **50** | **65** | **58** | **46** | **1** |

**219 propozycji do rozważenia** to suma P0–P3. SET-11 (własny CSS całej aplikacji) pozostaje w katalogu dla porównania. Osobno §5 wymienia 16 wyłączeń. P0 i P1 razem dają 115 pozycji. Wielkość wiersza w tabeli nie odpowiada nakładowi pracy.

**Proponowany zakres P0 wynosi 50 pozycji.** Z P1 przesunięto odzyskiwanie wątku (AGT-12), odświeżanie ustawień (SET-03), wybór motywu z podglądem (SET-19), odnajdywanie programów po starcie z ikony (DSK-05) i migracje bazy (DIA-04). Z P2 przesunięto aktualizacje aplikacji przez GitHub Releases (DSK-03). Instalacja, poprawność zapisu, prywatność i testy na trzech systemach obowiązują przekrojowo.

## 4. Funkcje szczegółowo

### A. Agenci i integracje (AGT)

| ID | Funkcja | Projekt w Rust | Moduł | P |
|---|---|---|---|---|
| AGT-01 | Kontrakt adaptera: otwarcie/wznowienie sesji, start tury, steer, przerwanie, odpowiedź na prośbę, snapshot, rollback, fork, compaction, zmiana modelu | Port `AgentDriver` otwiera sesję i zwraca uchwyt sterujący oraz odbiornik aktualizacji (§6.4). P0 obejmuje start, odpowiedź na zgodę, Stop i zamknięcie. Funkcje dodatkowe są negocjowane. | `bc-engine/agents` | P0 |
| AGT-02 | Capabilities deklarowane przez adapter. UI nigdy nie sprawdza nazwy providera | `SessionCapabilities` powstaje po inicjalizacji i otwarciu sesji. Zmiany opcji aktualizują tylko wskazaną sesję. Brak danych oznacza brak podstaw do włączenia funkcji. | `bc-engine/agents` | P0 |
| AGT-03 | **Claude Code – dzień 0, przez ACP** | Profil `claude-acp`, polecenie dla konkretnego systemu z §6.4. Sprawdzić logowanie w procesie uruchomionym z aplikacji. | `bc-agent/acp` | P0 |
| AGT-04 | **Codex – dzień 0, przez ACP** | Profil `codex-acp`, pakiet `@agentclientprotocol/codex-acp`. Wybór metody logowania na podstawie odpowiedzi adaptera. | `bc-agent/acp` | P0 |
| AGT-05 | Wspólny adapter ACP z profilem domyślnym i trzema przetestowanymi profilami | `agent-client-protocol`, wersjonowane mapowanie JSON-RPC po stdio. Lokalna komenda tylko z ustawień użytkownika. | `bc-agent/acp` | P0 |
| AGT-06 | Obsługa kilku kont jednego agenta i wybór instancji (`CLAUDE_CONFIG_DIR`, osobny `CODEX_HOME`) | `ProviderInstance` ma własny identyfikator, profil, katalog i listę dozwolonych zmiennych. Ustawienia zawierają wyłącznie referencje do sekretów. | `bc-engine/agents` | P1 |
| AGT-07 | Katalog modeli: wbudowany manifest + modele zgłoszone przez providera + modele własne + zapamiętane domyślne | Modele sesji i opcje zwrócone przez agenta. Brak listy pozostawia domyślny wybór agenta. Własny katalog może wzbogacić opis, bez dodawania nieobsługiwanych modeli. | `bc-engine/agents` | P0 |
| AGT-08 | Wybór modelu, effort i trybu per wątek. Zmiana w trakcie wątku | `ModelSelection` wskazuje instancję i opcje sesji. UI utrwala wybór po potwierdzeniu przez adapter. Zmiana wymagająca nowej sesji jest jawna. | `bc-core` | P0 |
| AGT-09 | Tryby uprawnień: Supervised / Auto-accept edits / Auto / Full access – mapowane na natywne, nigdy emulowane | Pierwszeństwo `configOptions`, starsze `modes` gdy brak opcji. Pokazujemy nazwy, opisy i identyfikatory agenta. Tryb pracy sam w sobie nie jest zgodą na wykonanie polecenia. | `bc-engine/agents` | P0 |
| AGT-10 | Prośby runtime: zgoda na narzędzie, pytanie do użytkownika (odpowiedź może mieć pliki), prośba o sekret | P0 obejmuje `session/request_permission` oraz anulowanie. Pytania przy obsłudze elicitation. Sekrety tylko odrębnym kanałem (TOOL-05). | `bc-core` | P0 |
| AGT-11 | Fazy startu sesji tylko z prawdziwych sygnałów (bez udawanych spinnerów) | `SessionStatus` zmieniany wyłącznie zdarzeniami adaptera | `bc-engine/agents` | P0 |
| AGT-12 | Odtworzenie wątku i bezpieczna kontynuacja po restarcie | Lokalna historia dostępna zawsze. `session/load` tylko przy `loadSession`, bez duplikatów. Gdy odzyskanie się nie powiedzie, oznaczyć przerwanie i zaproponować nową sesję (§6.3). | `bc-engine` | P0 |
| AGT-13 | Steer (wiadomość do trwającej tury) vs kolejka | `SendIntent::{Queue, Steer, Immediate}`. Kolejka lokalna w P0. Przekazanie do aktywnej tury tylko po potwierdzeniu obsługi. | `bc-core` | P1 |
| AGT-14 | Przerwanie tury z timeoutem i wymuszonym zatrzymaniem procesu | Powiadomienie `session/cancel`, zamknięcie zgód, oczekiwanie na wynik pierwotnego promptu. Limit czasu i sprzątanie procesów sesji przez `ProcessSupervisor`. | `bc-agent/acp` | P0 |
| AGT-15 | Compaction (`/compact`), wskaźnik okna kontekstu, zużycie tokenów tury | Obsługiwane komendy oraz zgłoszone przez agenta zdarzenia zużycia i kompresji. Koszt nieznany jest odróżniony od zerowego. | `bc-engine/agents` | P1 |
| AGT-16 | Rollback i fork wątku u providera (podstawa „edit from here” i side chatów) | opcjonalne `rollback()`/`fork()` + `caps.checkpointing` | `bc-engine/agents` | P1 |
| AGT-17 | Widok zagnieżdżonych sesji i obsługa zgód subagentów w wątku nadrzędnym | `TurnItem::Subagent` z `parent_node`. Prośby subagenta trafiają do kolejki próśb rodzica. Szczegóły w §6.4. | `bc-core` | P1 |
| AGT-18 | Praca w tle providera (background commands/tasks, monitor), czekanie na nią przed końcem tury | `background_work` w projekcji, wskaźnik „pracuje w tle”, `stop_task()` | `bc-core` | P2 |
| AGT-19 | Zmiana agenta w trakcie wątku z ograniczoną historią | `ContextHandoff::build` wyznacza fragment historii według budżetu. Przed wysłaniem pokazujemy jego treść i odbiorcę. | `bc-engine` | P2 |
| AGT-20 | Limity subskrypcji i automatyczne wznowienie po resecie limitu | Zgłoszony limit i czas odnowienia. Automatyczne wznowienie tylko na wyraźne zlecenie i po ustaleniu wyniku poprzedniej tury. | `bc-engine` | P2 |
| AGT-21 | Sugestia następnego promptu od providera | `AgentEvent::PromptSuggestion` → ghost text w composerze (CMP-17) | `bc-engine/agents` | P2 |
| AGT-22 | Instalacja i aktualizacja agentów z rejestru ACP, status (brak / niezalogowany / gotowy, wersja) | Zatwierdzony manifest dla systemu, CPU i ABI, weryfikacja archiwów lub zablokowanych zależności npm, możliwość cofnięcia aktualizacji. W M1 instalacja i diagnostyka trzech profili. Ogólna przeglądarka rejestru później. | `bc-agent/install` | P0 |
| AGT-23 | Import sesji i projektów z Claude/Codex/Pi | parsowanie `~/.claude/projects/**/*.jsonl`, `~/.codex/sessions/**` → wątki z natywnym id do `resume` | `bc-engine/import` | P2 |
| AGT-24 | Wysyłanie feedbacku do providera | opcjonalna metoda adaptera | `bc-engine/agents` | P3 |
| AGT-25 | Diagnostyka protokołu | Domyślnie metadane. Zapis zanonimizowanych ramek tylko podczas wybranej sesji diagnostycznej, limity i automatyczne wygaszanie. Bez sekretów, treści plików i nagłówków autoryzacji. | `bc-engine/agents` | P1 |
| AGT-26 | Nagrane fixture'y protokołu (testy adapterów bez prawdziwego agenta. T3: `provider-testing`, nagrania replay Claude) | Syntetyczne transkrypty i oczyszczone nagrania trzech profili. `ReplayTransport` odtwarza m.in. odmowę, anulowanie, błędną ramkę i zamknięcie procesu. | `bc-agent/tests` | P0 |
| AGT-27 | Tryb planowania, plan proponowany („wykonaj plan”), lista TODO agenta | `TurnItem::{ProposedPlan, TodoList}` + akcja `ImplementPlan` | `bc-core` | P1 |
| AGT-28 | Generowanie tekstu osobnym tanim modelem (tytuły, nazwy gałęzi, commity, opis PR, czyszczenie dyktowania): OpenAI, Anthropic, OpenRouter, zgodne z OpenAI (Ollama) | Opcjonalny `TextGenerator` wybrany przez użytkownika. Lokalny tytuł z początku promptu jako domyślny. Przekazywanie treści odrębnej usłudze wymaga włączenia. | `bc-agent/textgen` | P1 |
| AGT-29 | **Kilo Code – dzień 0, przez ACP** | Profil `kilo`, plik wykonywalny dla systemu z argumentem `acp` lub zweryfikowany pakiet `@kilocode/cli`. | `bc-agent/acp` | P0 |
| AGT-30 | Strona klienta ACP: agent prosi **nas** o pliki, terminal i zgody | Obsługa zgód, `fs/read_text_file`, `fs/write_text_file` oraz cyklu `terminal/*` przez usługi klienta. Deklarujemy wyłącznie działające możliwości. Proces agenta może też wykonywać operacje samodzielnie. | `bc-agent/acp` | P0 |
| AGT-31 | Logowanie agentów ACP | `authMethods` określa dostępne ścieżki. `authenticate` tylko dla metod, które go przewidują. Logowanie w przeglądarce lub CLI według profilu, potem sprawdzenie dostępu. | `bc-agent/acp` | P0 |
| AGT-32 | Profile agentów: specyfika danego agenta bez `if` w UI (T3: `claudeAcp.ts` – narzędzie `Task`/`Agent` jako subagent. `opencodeAcp.ts`, `kimiAcp.ts`…) | `AcpAgentProfile` tłumaczy rozszerzenia i metadane. Trzy minimalne profile są w P0. Tu dochodzą rozszerzenia, subagenci i dalsze profile. | `bc-agent/acp` | P1 |
| AGT-33 | Natywne adaptery (Claude `stream-json`, Codex `app-server`) | Dopiero po wykazaniu braku konkretnej funkcji w ACP i rozszerzeniach. Nowy `AgentDriver` z tym samym zestawem testów. | `bc-agent/native` | P3 |
| AGT-34 | Instrukcje i narzędzia projektu: `AGENTS.md`, `CLAUDE.md`, skille, komendy i serwery MCP z repozytorium działają od razu po otwarciu folderu | Pliki czyta program dostawcy w katalogu projektu. Aplikacja niczego nie przepisuje, nie wyłącza i pokazuje, co znalazła (§6.4). | `bc-agent/acp`, `bc-ui/project` | P1 |

### B. Wątki, projekty, nawigacja (THR)

| ID | Funkcja | Projekt w Rust | Moduł | P |
|---|---|---|---|---|
| THR-01 | Dodanie/otwarcie projektu (folder) | `ProjectId` i lista repozytoriów w SQLite. Wybór folderu przez GPUI, obsługa folderu bez Git oraz kontrola zaufania (§6.7). | `bc-engine/projects` | P0 |
| THR-02 | Nowy projekt (git init), klonowanie | `git init` / `git clone` (postęp w toaście) | `bc-platform/git` | P2 |
| THR-03 | Przypinanie/archiwizacja projektów, ikony projektów | Flagi w bazie oraz kolor i inicjał projektu. Logo z repozytorium tylko po sprawdzeniu formatu i rozmiaru. | `bc-core` | P2 |
| THR-04 | Wątki scratch (bez projektu) | `ThreadWorkspace::Scratch(path)` w `data/scratch/<id>` (§6.8). | `bc-core` | P1 |
| THR-05 | Środowisko wątku: lokalny katalog vs nowy worktree (domyślny tryb per projekt) | `ThreadWorkspace::{Local, Worktree { repo, path, branch }}` | `bc-core` | P1 |
| THR-06 | Start w tle, „wyślij i następny wątek”, „wyślij i nowy wątek” | warianty akcji `Send` → komenda + nawigacja | `bc-ui/chat` | P1 |
| THR-07 | Uruchomienie na kilku modelach naraz (Shift+klik: wątek i worktree per model) | fan-out `CreateThread` × N ze wspólnym `group_id` | `bc-core` | P2 |
| THR-08 | Przeniesienie wątku do innego projektu | komenda `MoveThread` | `bc-core` | P3 |
| THR-09 | Sekcje sidebaru: Pinned, Active, Working, Settled, Snoozed, Archived | sekcja wyliczana z projekcji. Jedna wirtualizowana lista z nagłówkami | `bc-ui/sidebar` | P1 |
| THR-10 | Settle (zamknięcie wątku) + reguły auto-settle (np. 7 dni bez ruchu, PR zmergowany) | komenda `Settle`. Reguły w harmonogramie silnika | `bc-engine` | P1 |
| THR-11 | Snooze z presetami | `snoozed_until` + timer | `bc-engine` | P2 |
| THR-12 | Kolejność przeciąganiem, toast „cofnij” przez 5 s | GPUI `on_drag`/`on_drop`. `UndoToast` trzyma komendę odwrotną | `bc-ui/sidebar` | P2 |
| THR-13 | Grupy wątków, grupowanie po projekcie | tabela `thread_groups`. Tryb widoku w ustawieniach | `bc-ui/sidebar` | P2 |
| THR-14 | Tytuły: placeholder z pierwszego promptu, generowanie tanim modelem, regeneracja | Pierwsza linia promptu lokalnie, opcjonalne `GenerateTitle` według AGT-28. | `bc-engine` | P1 |
| THR-15 | Paleta Ctrl/Cmd+K: wątki, gałęzie, PR, treść wiadomości, akcje | `CommandPalette` (picker) + `nucleo-matcher` + SQLite FTS5 dla treści | `bc-ui/workspace` | P1 |
| THR-16 | Znajdź w wątku (Ctrl/Cmd+F) | szukanie w załadowanym oknie + FTS5 dla reszty → przewinięcie do trafienia | `bc-ui/chat` | P1 |
| THR-17 | Wstecz/naprzód, ponowne otwarcie zamkniętego widoku | `NavigationHistory` w Workspace | `bc-ui/workspace` | P2 |
| THR-18 | Następny/poprzedni wątek, przypnij, stop, cofnij (`thread.*`) | akcje GPUI + domyślny keymap | `bc-ui/workspace` | P1 |
| THR-19 | Kopiuj referencję wątku | `bc://thread/<id>` do schowka | `bc-ui/chat` | P3 |
| THR-20 | Wątek w osobnym oknie (pop-out) | Drugi `Workspace` subskrybuje ten sam wątek. Okna mają niezależny fokus i przewinięcie. | `bc-app` | P2 |
| THR-21 | Side chat (`/side`, `/btw`, „zapytaj o zaznaczenie”) w prawym panelu | wątek-dziecko przez `fork` (lub handoff kontekstu) jako panel | `bc-ui/chat` | P2 |
| THR-22 | Subagenci w rozmowie: lista ze stanem, wejście do rozmowy każdego z nich, polecenie, które dostał, i jego wynik. Później także delegowane zadania (TOOL-06) | widok projekcji `subagents`, rozmowa subagenta tylko do odczytu w prawym panelu (§6.4) | `bc-ui/chat` | P1 |
| THR-23 | Powiadomienia: koniec tury / potrzebna zgoda (gdy okno nieaktywne), licznik oczekujących | `NotificationService` obsługuje systemowe powiadomienia i skrzynkę w aplikacji. Treść rozmowy domyślnie ukryta. | `bc-platform` | P1 |
| THR-24 | Powiązane elementy (PR/issue podlinkowane do wątku) | tabela `thread_links` | `bc-core` | P2 |
| THR-25 | Serwery deweloperskie uruchomione w wątku wraz z portami | śledzenie procesów-dzieci + wykrywanie nasłuchujących portów (`listeners`/`netstat2`) | `bc-platform/process` | P2 |
| THR-26 | Tagi wątków, wyszukiwanie wątków po stanie | kolumny + FTS5 | `bc-store` | P3 |

### C. Oś czasu – renderowanie odpowiedzi (TML)

| ID | Funkcja | Projekt w Rust | Moduł | P |
|---|---|---|---|---|
| TML-01 | Wirtualizowana oś czasu o zmiennej wysokości. Ograniczone okna historii z lukami. Doładowywanie przy przewijaniu | Lista o zmiennej wysokości, stronicowanie po `(ThreadId, seq)`, osobny licznik rewizji, utrzymanie kotwicy przewinięcia. | `bc-ui/chat` | P0 |
| TML-02 | Streaming tekstu z koalescencją delt | silnik scala delty co ~16 ms (T3: `ProviderTextDeltaCoalescer`). UI dopisuje do ostatniego bloku | `bc-engine` | P0 |
| TML-03 | Markdown (nagłówki, listy, tabele, linki, cytaty) | `TextView::markdown` z GPUI Kit z obsługą odnośników, strumienia i działań na blokach kodu. Pomiar kosztu aktualizacji dużej odpowiedzi. | `bc-ui/markdown` | P0 |
| TML-04 | Bloki kodu z podświetlaniem i przyciskiem „kopiuj” | syntect (już jest w gpui-kit) albo tree-sitter | `bc-ui/markdown` | P0 |
| TML-05 | Matematyka (KaTeX) i diagramy (mermaid) | Opcjonalny izolowany widok HTML i dostęp do źródła wzoru lub diagramu. | `bc-ui/markdown` | P3 |
| TML-06 | Zwijane uzasadnienie udostępnione przez agenta | Wyłącznie treści jawnie przekazane do prezentacji. Brak bloku pozostawia oś czasu bez tej sekcji. | `bc-ui/chat` | P0 |
| TML-07 | Grupy wywołań narzędzi, log aktywności | kolejne narzędziowe `TurnItem` grupowane w `ToolGroup` (licznik, status, czas) | `bc-ui/chat` | P0 |
| TML-08 | Wykonanie komendy z wyjściem na żywo (poza event logiem) | `CommandOutputHub` przechowuje bufor cykliczny oraz numer fragmentu. Przy luce pobieramy aktualny wycinek. Trwałe podsumowanie ma limit rozmiaru. | `bc-engine` | P0 |
| TML-09 | Zmiana pliku (file_change) z mini-diffem | `FileChange` wskazuje dokument i odwołanie do zmian. Gdy agent nie przekazał patcha, UI oferuje bieżący diff z Git z opisem źródła. | `bc-ui/chat` | P0 |
| TML-10 | File search, web search, narzędzia MCP (dynamic_tool) – renderer ogólny | renderer domyślny: nazwa, argumenty (JSON), wynik obcięty z „pokaż więcej” | `bc-ui/chat` | P0 |
| TML-11 | Tryby wyświetlania aktywności: wszystko / ukryj udane / ukryj wszystko / Zen | ustawienie `chat.activity_display` jako filtr renderowania | `bc-ui/chat` | P1 |
| TML-12 | Karty zgód, pytań (z załącznikami w odpowiedzi), sekretów | P0 to karty zgód z dostępnymi opcjami, anulowaniem i stanem wygaśnięcia. Pytania i sekrety według AGT-10. | `bc-ui/chat` | P0 |
| TML-13 | TODO, plan proponowany, powiadomienia systemowe, błędy, compaction, checkpoint, handoff jako elementy osi | renderer per `TurnItemKind` | `bc-ui/chat` | P1 |
| TML-14 | Zaznaczanie/kopiowanie tekstu odpowiedzi, „cytuj zaznaczenie z komentarzem” | Zweryfikować `TextView::selectable` w długich wirtualizowanych wątkach i na granicach bloków. Zapewnić kopiowanie całego bloku i wiadomości. | `bc-ui/chat` | P1 |
| TML-15 | Obrazy w odpowiedziach i wynikach narzędzi | `img()` z blob store, miniatury, podgląd po kliknięciu | `bc-ui/chat` | P1 |
| TML-16 | Linki do plików w treści (otwórz w edytorze/panelu plików) | rozpoznawanie `ścieżka:linia` → akcja `OpenFile` | `bc-ui/markdown` | P1 |
| TML-17 | Separator nowej sesji (`/clear`), znacznik compaction | `TurnItem::SystemNotice` | `bc-ui/chat` | P1 |
| TML-18 | Ogłoszenia dla czytników ekranu | Testy czytników ekranu i komunikaty po zakończeniu odpowiedzi, bez odczytywania każdej delty. | `bc-ui` | P3 |
| TML-19 | Zapamiętana pozycja przewinięcia i rozwinięcia per wątek | `ui_state` w SQLite | `bc-ui/chat` | P2 |
| TML-20 | Czas, czas trwania tury, koszt/tokeny tury | metadane `Run` w projekcji | `bc-ui/chat` | P1 |

### D. Edytor wiadomości (CMP)

| ID | Funkcja | Projekt w Rust | Moduł | P |
|---|---|---|---|---|
| CMP-01 | Wielowierszowa wiadomość, Enter wysyła, Shift+Enter wstawia wiersz, limit 120 tys. Znaków | Na początek `Editor` z GPUI Kit i pasek załączników. Własny edytor dopiero przy CMP-02. | `bc-ui/composer` | P0 |
| CMP-02 | Rich-text z żywym markdownem (listy, bloki kodu) i chipami inline | własny element na `EntityInputHandler` + `ropey`. Chipy jako atomowe zakresy renderowane inline – **duży koszt** | `bc-ui/composer` | P2 |
| CMP-03 | Wklejenie > 32 KiB staje się załącznikiem-plikiem | obsługa paste | `bc-ui/composer` | P1 |
| CMP-04 | Wklejanie i przeciąganie obrazów, plików i folderów, do 100 załączników z limitami rozmiaru | Załączniki z kontrolą rozmiaru i możliwości sesji. Przed wysłaniem pokazujemy co zostanie udostępnione. Folder oznacza wybór zakresu, bez automatycznego wysyłania całego drzewa. | `bc-ui/composer` | P0 |
| CMP-05 | Zmniejszanie dużych obrazów, konwersja HEIC | crate `image`. HEIC przez `libheif-rs` | `bc-platform/media` | P2 |
| CMP-06 | Pasek composera: model, effort, tryb, uprawnienia, gałąź/worktree. Skróty `composer.*` | W P0 wybór agenta i opcji zwróconych przez sesję oraz bieżąca gałąź. Kontrolki worktree razem z GIT-02. | `bc-ui/composer` | P0 |
| CMP-07 | Kolejka wiadomości: widok, edycja, usuwanie, „steer” zakolejkowanej | Lokalna trwała kolejka FIFO per wątek. Warunkowa obsługa sterowania trwającą turą według AGT-13. | `bc-ui/composer` | P0 |
| CMP-08 | Szkic per wątek przetrwa restart | tabela `drafts`, zapis z debounce | `bc-ui/composer` | P1 |
| CMP-09 | Historia promptów strzałką w górę | zapytanie o ostatnie wiadomości użytkownika | `bc-ui/composer` | P1 |
| CMP-10 | Stash promptów (Ctrl/Cmd+S, do 100) | tabela `prompt_stash` + picker | `bc-ui/composer` | P2 |
| CMP-11 | Komendy `/`: aplikacji (`/clear`, `/side`, `/goal`), natywne providera, własne użytkownika | `SlashCommandRegistry` i aktualizacje `available_commands_update`, rozstrzyganie konfliktu nazw. | `bc-ui/composer` | P1 |
| CMP-12 | Skille `$` (lista, wyłączanie) | odkrywanie `SKILL.md` + lista od providera. `disabled_skills` | `bc-ui/composer` | P2 |
| CMP-13 | Chip `@plik` (kontekst pliku) | `ContextChip::File` → serializacja do promptu (ścieżka/treść) | `bc-ui/composer` | P1 |
| CMP-14 | Pozostałe chipy: `@wątek`, `@projekt`, `@model`, `#PR`, fragment terminala, komentarz z review | kolejne warianty `ContextChip` | `bc-ui/composer` | P2 |
| CMP-15 | „Edit from here”: cofnięcie do wiadomości, opcjonalnie z przywróceniem plików | Sprawdzenie możliwości wycofania po stronie agenta przed zmianą plików. Alternatywa to jawne utworzenie nowego wątku z wybranym kontekstem (§6.8). | `bc-engine` | P1 |
| CMP-16 | Cytowanie zaznaczenia z odpowiedzi z komentarzem | `ContextChip::Quote` (zależy od TML-14) | `bc-ui/composer` | P2 |
| CMP-17 | Sugerowany następny prompt (Tab akceptuje) | ghost text z AGT-21 | `bc-ui/composer` | P2 |
| CMP-18 | `/goal` – cel wątku | pole w projekcji + banner | `bc-core` | P3 |
| CMP-19 | Dyktowanie w composerze | patrz VOI-01 | `bc-platform/speech` | P3 |
| CMP-20 | Podgląd załączników (kod, md, html, csv, audio, zip, pdf, office, pliki z hasłem) | wspólny `FilePreview` z panelu plików (PNL-06/07/17) | `bc-ui/files` | P2 |
| CMP-21 | RTL, sprawdzanie pisowni | Oddzielić układ tekstu od opcjonalnej usługi korekty zależnej od systemu. | `bc-ui/composer` | P3 |
| CMP-22 | Placeholdery, podpowiedzi skrótów, licznik znaków | Licznik na podstawie aktualnego szkicu. Skróty pobierane z aktywnej mapy klawiszy. | `bc-ui/composer` | P1 |

### E. Git, worktree, checkpointy, diff (GIT)

| ID | Funkcja | Projekt w Rust | Moduł | P |
|---|---|---|---|---|
| GIT-01 | Status git w drzewie i nagłówku (gałąź, liczba zmian) | Status z CLI w tle. Obserwacja katalogu roboczego i ścieżek rozwiązanych przez `git rev-parse`. Pełne odświeżenie po przepełnieniu kolejki obserwatora lub powrocie do okna. | `bc-platform/git` | P0 |
| GIT-02 | Worktree per wątek (lokalizacja, nazwa gałęzi z textgen, submoduły, sparse checkout) | `git worktree add -b <branch> <path>`. Ustawienia `worktree.*` | `bc-platform/git` | P1 |
| GIT-03 | Skrypty projektu (`t3.json`: `runOnWorktreeCreate`, `runOnSettle`, `stopOnSettle`, `previewUrl`, `worktreeLayout`) | `.better-code.json` i opcjonalny import z `t3.json`. Uruchomienie skryptu dopiero po obejrzeniu i zatwierdzeniu konkretnej wersji. | `bc-engine` | P2 |
| GIT-04 | Sprzątanie worktree (reguły, po settle/archiwizacji, z potwierdzeniem) | efekt `CleanupWorktree` | `bc-engine` | P2 |
| GIT-05 | Checkpointy jako ukryte refy (snapshot przed/po turze, bez ruszania indeksu użytkownika) | Osobny `GIT_INDEX_FILE` zainicjalizowany z drzewa bazowego, jawna lista ścieżek i `refs/better-code/checkpoints/…`. Ochrona plików użytkownika według §6.8. | `bc-platform/git` | P1 |
| GIT-06 | Zmiany zarejestrowane w czasie tury | Porównanie dwóch punktów kontrolnych z informacją o równoległych zmianach. Sam Git nie ustala autorstwa. | `bc-platform/git` | P1 |
| GIT-07 | Panel diff ze źródłami: tura / niezatwierdzone / zmiany gałęzi (vs merge-base) / commit | `enum DiffSource` → patch → gpui-kit `Diff` (w PoC jest już diff projektu) | `bc-ui/code` | P1 |
| GIT-08 | Ustawienia diffu: split/unified, paleta dla daltonistów, ignoruj białe znaki, domyślnie zwinięte | `DiffSettings`, `DiffMode`, `git diff -w` | `bc-ui/code` | P2 |
| GIT-09 | Szukanie w diffie, wybór repozytorium | wyszukiwarka w widoku. Picker repo | `bc-ui/code` | P2 |
| GIT-10 | Komentarze review inline w diffie → chipy w composerze | anotacje linii → `ContextChip::ReviewComment` | `bc-ui/code` | P2 |
| GIT-11 | Edytor plików przestrzeni roboczej | Przenieść widok PoC. Otwarcie, zmiana, zapis, konflikt i zamknięcie przez wspólną usługę dokumentów (§6.8). | `bc-ui/code` | P0 |
| GIT-12 | Commit / push / „jednym klikiem” commit+push+PR z wygenerowaną wiadomością | Jawny wybór plików i zmian w indeksie, podgląd komunikatu, `git commit` i osobne potwierdzenie publikacji. PR po SCM-02. | `bc-platform/git` | P1 |
| GIT-13 | Widok commitów | `git log` stronicowany + diff commita | `bc-ui/code` | P2 |
| GIT-14 | Przełączanie i tworzenie gałęzi z composera | `git switch` / `git switch -c` + picker | `bc-platform/git` | P1 |
| GIT-15 | Projekty wielorepo: wykrywanie, foldery zewnętrzne, diff i akcje per repo, worktree per repo | model `Project { repos }` od M0. UI później | `bc-core` | P3 |
| GIT-16 | Auto-pull | timer + `git pull --ff-only` | `bc-platform/git` | P3 |
| GIT-17 | Obsługa hooków przy push (pytanie użytkownika) | dialog przed push | `bc-platform/git` | P3 |
| GIT-18 | Bezpieczne przywracanie checkpointu (ostrzeżenie o niezapisanych zmianach, zakres per wątek) | Wstępna kontrola stanu dysku, indeksu, buforów i sesji agenta. Podgląd, kopia sprzed przywrócenia oraz plan naprawy częściowej operacji. | `bc-platform/git` | P1 |

### F. Hosting kodu: PR, CI, issues (SCM)

| ID | Funkcja | Projekt w Rust | Moduł | P |
|---|---|---|---|---|
| SCM-01 | Adaptery hostów (GitHub, GitLab, Forgejo, Bitbucket, Azure…) przez CLI lub token | `SourceControlHost`. Na początek GitHub przez `gh` użytkownika. | `bc-platform/scm` | P2 |
| SCM-02 | Tworzenie PR (tytuł i opis z textgen) | `gh pr create` | `bc-platform/scm` | P2 |
| SCM-03 | Widok PR: review, merge, zapisane widoki, „oznacz plik jako przejrzany”, przewodniki review | `gh pr view --json …` + panel diff | `bc-platform/scm` | P3 |
| SCM-04 | Obserwowanie PR (polling co 2 min, budzi agenta) | harmonogram + `gh pr checks` | `bc-platform/scm` | P3 |
| SCM-05 | Logi CI, ponowne uruchomienie | `gh run view --log-failed`, `gh run rerun` | `bc-platform/scm` | P3 |
| SCM-06 | Zależne od siebie pull requesty | Relacja nadrzędnego PR, kolejność zmian oraz widok zależności po wdrożeniu SCM-03. | `bc-platform/scm` | P3 |
| SCM-07 | Issue trackery (GitHub, Linear, Jira) | `trait IssueTracker` + `reqwest` | `bc-platform/scm` | P3 |
| SCM-08 | Publikacja projektu (utworzenie repo zdalnego) | `gh repo create` | `bc-platform/scm` | P3 |

### G. Panele: terminal, pliki, przeglądarka (PNL)

| ID | Funkcja | Projekt w Rust | Moduł | P |
|---|---|---|---|---|
| PNL-01 | Prawy panel z zakładkami (Browser, Terminal, Files, Diff, PR, Linked, Device, Side chat) | Rejestr fabryk paneli i stabilne identyfikatory. W M1 układ z panelem plików. Kolejne panele dodajemy wraz z ich modułami. | `bc-ui/workspace` | P0 |
| PNL-02 | Terminal PTY, scrollback 5000 linii / 8 MiB, własna powłoka | `portable-pty` z ConPTY na Windows i PTY na Unix. Model siatki oddzielony od renderowania GPUI. Terminal interaktywny jest niezależny od procesów ACP. | `bc-platform/pty` | P1 |
| PNL-03 | Wiele terminali, split poziomy/pionowy, następny/poprzedni | drzewo splitów w `TerminalPane` | `bc-ui/terminal` | P2 |
| PNL-04 | Linki w terminalu (ścieżki, URL), fragment terminala jako chip | regex po liniach siatki | `bc-ui/terminal` | P2 |
| PNL-05 | Panel plików (drzewo, ikony, status git) | **jest w PoC** (`project_panel`) | `bc-ui/code` | P0 |
| PNL-06 | Podgląd: obrazy, markdown, CSV, HTML | Obrazy i tekst w GPUI. HTML przez opcjonalny `PreviewHost` z bezpiecznym widokiem źródła. | `bc-ui/files` | P1 |
| PNL-07 | Podgląd: PDF, wideo, dźwięk | Wspólny `FilePreview`. PDFium lub moduły systemu, odtwarzacz systemowy. Wybór po próbie na macOS i Windows. | `bc-ui/files` | P1 |
| PNL-08 | Wbudowana przeglądarka (URL, odśwież, zoom, viewporty, szukaj) | Oddzielny profil przeglądarki w `PreviewHost`, bez uprawnień wyników agentów. Otwieranie adresu w systemowej przeglądarce na życzenie. | `bc-ui/browser` | P2 |
| PNL-09 | Element picker, adnotacje jako chipy, nagrywanie | Osobna sesja narzędziowa. Każda strona i operacja wymaga ustalonego zakresu dostępu. | `bc-ui/browser` | P3 |
| PNL-10 | Narzędzia agenta `preview_*` (open, act, snapshot, wait_for, evaluate, recording, „przejmij kontrolę”) | Opcjonalny izolowany proces automatyzacji przeglądarki. CDP pozostaje implementacją specyficzną dla Chromium. | `bc-ui/browser` | P3 |
| PNL-11 | Mini-player podglądu (PiP) | osobne małe okno GPUI z webview | `bc-ui/browser` | P3 |
| PNL-12 | Urządzenia w oknie aplikacji: symulator iOS i emulator Androida na macOS, emulator Androida na Windows. Później narzędzia agenta `device_*` | Wspólny panel „Urządzenie” i oddzielne integracje dla Androida i iOS (§6.6). iOS wymaga macOS z Xcode. | `bc-platform/devices` | P1 |
| PNL-13 | SnapShot: zrzut okna + tekst dostępności do szkicu | `CaptureService` uwzględnia uprawnienia systemowe i portal na Waylandzie. Użytkownik widzi podgląd przed udostępnieniem. | `bc-platform/media` | P3 |
| PNL-14 | Ulubione pliki, „otwórz w zewnętrznym edytorze” | lista w ustawieniach. `code -g ścieżka:linia` | `bc-ui/code` | P2 |
| PNL-15 | Menu kontekstowe plików i folderów: pokaż w Finderze / Eksploratorze, kopiuj ścieżkę, nowy, zmień nazwę, do Kosza | Menu GPUI Kit, `reveal_path` i `open_with_system`. Zmiany na dysku przez `DocumentService`, tylko w folderze projektu. | `bc-ui/files`, `bc-platform/files` | P1 |
| PNL-16 | Podpowiedzi z language servera: typ po najechaniu, błędy, definicja, uzupełnianie. Najpierw TypeScript | Klient LSP z serwerem na projekt, podpięty do `HoverProvider`, `DefinitionProvider` i `CompletionProvider` z GPUI Kit. Serwer przypięty i pobierany za zgodą, kod projektu uruchamiany tylko po udzieleniu zaufania. Wybór serwerów: [decyzja](LANGUAGE-SERVERY.md). `bc-engine` używa tylko typów wiadomości z `lsp-types`. | `bc-platform/lsp`, `bc-ui/hints` | P1 |
| PNL-17 | Podgląd: Office, EPUB, notebook, fonty, ZIP, mermaid | Wspólny `FilePreview`, `zip`… | `bc-ui/files` | P3 |

### H. Narzędzia dla agentów i HTML (TOOL)

| ID | Funkcja | Projekt w Rust | Moduł | P |
|---|---|---|---|---|
| TOOL-01 | Serwer MCP aplikacji z zakresem sesji | Most stdio do lokalnego IPC lub Streamable HTTP na interfejsie zwrotnym po negocjacji. Krótkotrwałe uwierzytelnienie poza argumentami procesu (§6.5). | `bc-mcp` | P1 |
| TOOL-02 | Jeden serwis, cienkie transporty (MCP, UI, CLI, harmonogram wołają to samo) | `trait Tool` + `ToolRegistry`. MCP tylko tłumaczy | `bc-engine/tools` | P1 |
| TOOL-03 | `html_render`: inline HTML w odpowiedzi (sandbox, motyw, rozwinięcie) | Wynik `html_render` jako załącznik i opcjonalny widok interaktywny zgodnie z §6.6. Biblioteka PoC wymaga osobnego sprawdzenia dla każdego systemu. | `bc-ui/preview` | P1 |
| TOOL-04 | `html_preview`: agent sprawdza HTML przed renderem (PNG, wysokość, konsola) | Zrzut przez możliwości danego backendu lub odrębny proces renderujący. Brak obsługi zgłaszamy agentowi. | `bc-ui/preview` | P2 |
| TOOL-05 | `request_secret`: prywatna karta na sekret, zwraca referencję lub plik | Kanał jednorazowy ograniczony do sesji i jednego odbiorcy. UI pokazuje odbiorcę, historia zawiera wyłącznie status. | `bc-engine/tools` | P2 |
| TOOL-06 | `delegate_task`, `task_status`, `task_cancel`, `orchestrator_capabilities` (subagenci na innym modelu/worktree) | wątek-dziecko z `parent_thread`. Wynik wraca do rodzica jako wiadomość | `bc-engine` | P2 |
| TOOL-07 | `t3_thread_*` (launch, send, wait, read, list, search, update, interrupt, organize), `create_threads` | komendy silnika wystawione jako narzędzia | `bc-engine/tools` | P3 |
| TOOL-08 | `t3_worktree_*` (list, status, handoff) | bc-platform/git + narzędzia | `bc-engine/tools` | P3 |
| TOOL-09 | `t3_project_*`, `t3_theme_*`, `t3_mcp_server_*` (agent konfiguruje aplikację) | narzędzia nad ustawieniami | `bc-engine/tools` | P3 |
| TOOL-10 | `schedule_task` i pokrewne | nad harmonogramem (AUT-01) | `bc-engine/tools` | P3 |
| TOOL-11 | `t3_attachment_*`, `t3_thread_send_attachments` | nad blob store | `bc-engine/tools` | P3 |
| TOOL-12 | `t3_background_wait`, `t3_queue`, `t3_pending_request`, `t3_submit_output` | sterowanie pracą w tle | `bc-engine/tools` | P3 |
| TOOL-13 | MCP Apps (standard ext-apps): interaktywne UI pod wywołaniem narzędzia | zasób `ui://` w sandboxowanym webview + most postMessage ↔ MCP | `bc-ui/preview` | P3 |
| TOOL-14 | Prezentacja narzędzi MCP (ikony, krótkie nazwy, budżety rozmiaru odpowiedzi) | `ToolPresentation` w rejestrze. Limity rozmiaru wyniku | `bc-engine/tools` | P2 |
| TOOL-15 | Rejestr rendererów wyników narzędzi w UI | Rejestr oparty na zaufanym źródle, identyfikatorze narzędzia i wersji wyniku. Nieznane wyniki traktowane jako tekst. | `bc-ui/chat` | P1 |

### I. Serwery MCP i skille (MCP)

| ID | Funkcja | Projekt w Rust | Moduł | P |
|---|---|---|---|---|
| MCP-01 | `mcpServers` (stdio/HTTP), `${ENV}` w wartościach, nadpisania per projekt | Serwery w ustawieniach użytkownika. Import z projektu po potwierdzeniu. Jawny wybór udostępnianych zmiennych i odwołań do sekretów. | `bc-mcp` | P1 |
| MCP-02 | Przekazanie serwerów MCP agentom | Zatwierdzona lista `mcpServers` przy tworzeniu i ładowaniu sesji. HTTP/SSE wyłącznie po negocjacji. Test połączenia dla każdego profilu, również przez stdio. | `bc-agent/acp` | P1 |
| MCP-03 | OAuth do serwerów MCP (logowanie przez providera) | opcjonalne `mcp_sign_in()`. URL w przeglądarce | `bc-engine/agents` | P2 |
| MCP-04 | Bramka MCP i toolSearch przy wielu serwerach | Wyszukiwanie i udostępnianie ograniczonej listy narzędzi z kontrolą zakresu. | `bc-mcp` | P3 |
| MCP-05 | Import serwerów „znalezionych u agentów” (`~/.claude.json`, `~/.codex/config.toml`) | `serde_json` / `toml` | `bc-mcp` | P2 |
| MCP-06 | Skille: lista, wyłączanie, per projekt | patrz CMP-12 | `bc-mcp` | P2 |
| MCP-07 | Status serwerów MCP (połączony/błąd) | zdarzenia adaptera | `bc-ui/chat` | P2 |

### J. Ustawienia, skróty, wygląd (SET)

| ID | Funkcja | Projekt w Rust | Moduł | P |
|---|---|---|---|---|
| SET-01 | Warstwy ustawień globalnych oraz projektu | `SettingsStore` z listą dozwolonych pól i stałym priorytetem (§6.7). | `bc-engine/settings` | P0 |
| SET-02 | Typowane sekcje + schemat JSON (autouzupełnianie w edytorze) | `serde` i `schemars`. Ścisły JSON dla ustawień i motywów, pole wersji oraz migracje. | `bc-engine/settings` | P0 |
| SET-03 | Przeładowanie na żywo po edycji pliku | Obserwator katalogu z opóźnieniem scalającym zmiany. Przeładowanie atomowe także po podmianie pliku przez edytor. | `bc-engine/settings` | P0 |
| SET-04 | UI ustawień (general, chat, providers, diffs, worktrees, appearance, keybindings, voice, storage, secrets…) | Strony `SettingsPage` rejestrowane przez moduły. Strona **Dostawcy** ma priorytet P0, opis w §6.15 (PRV-01…10). | `bc-ui/settings` | P2 |
| SET-05 | `keybindings.json` z kontekstami `when` | Akcje i konteksty GPUI. Jeden plik użytkownika `keybindings.json` z walidacją i domyślną mapą dla danego systemu. | `bc-ui/workspace` | P1 |
| SET-06 | Edytor skrótów w UI | tabela akcji + nagrywanie skrótu | `bc-ui/settings` | P3 |
| SET-07 | Fokus obszarów F6 / Shift+F6 | lista `FocusHandle` obszarów w Workspace | `bc-ui/workspace` | P1 |
| SET-08 | Motyw jasny/ciemny/systemowy (osobny wybór motywu dla trybu jasnego i ciemnego), cykl motywów | GPUI Kit i ustawienia `theme.light`, `theme.dark` i `theme.mode`. Aktualizacja po zmianie wyglądu systemu. | `bc-ui/theme` | P0 |
| SET-09 | Import motywu VS Code (Open VSX) | mapowanie `colors` + `tokenColors` z VS Code → nasze tokeny + `highlight`. Najpierw plik z dysku, Open VSX później. | `bc-theme` | P1 |
| SET-10 | Obraz tła, przezroczystość / Mica okna, animacje paneli | `WindowBackgroundAppearance`, `appearance.*` | `bc-theme` | P3 |
| SET-11 | Custom CSS | nie dotyczy GPUI → zastępuje to plik motywu + nadpisania tokenów | — | N/D |
| SET-12 | Funkcje beta / Labs (flagi) | `labs.*` w ustawieniach | `bc-engine/settings` | P2 |
| SET-13 | Język interfejsu (i18n) | Angielski (domyślny) i polski w katalogu `bc-i18n`, sprawdzanym przy kompilacji. Wybór w Ustawieniach → Ogólne, zapis w `settings.json`. | `bc-i18n` | P0 |
| SET-14 | Częściowe motywy JSON z `extends` i odświeżaniem na żywo | Katalog `config/themes` z §6.8. Nasz loader rozwiązuje dziedziczenie przed przekazaniem palety do GPUI Kit. | `bc-theme` | P0 |
| SET-15 | **Tokeny aplikacji** (`app.*`: czat, sidebar, git, diff, terminal ANSI, karty zgód) + zakaz kolorów na sztywno w komponentach | Typowane tokeny wspólne i aplikacyjne, adapter do GPUI oraz kontrola brakujących wartości. Lint literałów jako pomoc w przeglądach. | `bc-theme` | P0 |
| SET-16 | **Nadpisania tokenów w ustawieniach** (`theme_overrides`) bez tworzenia całego motywu | `theme_overrides` używa tych samych nazw tokenów i tej samej walidacji co plik motywu (§6.12). | `bc-theme` | P0 |
| SET-17 | Schemat motywu, autouzupełnianie i informacja o błędach | Schemat formatu aplikacji, walidacja przed publikacją, ścieżka błędnego pola i zachowanie ostatniej prawidłowej palety. | `bc-theme` | P0 |
| SET-18 | Generator palety z 2–3 kolorów (tło, tekst, akcent) z kontrolą kontrastu | wyliczenie pełnej palety w OKLCH (`palette`), sprawdzenie kontrastu WCAG | `bc-theme` | P1 |
| SET-19 | Wybór motywu z podglądem na żywo (paleta komend: strzałki = podgląd, Enter = zapis, Esc = powrót) | Wybór z podglądem także bez edycji JSON, Enter zapisuje, Esc przywraca poprzedni wybór. | `bc-ui/settings` | P0 |
| SET-20 | Edytor motywu w aplikacji: tokeny w grupach, color picker, podgląd na żywo, duplikuj / zapisz / eksportuj | `ColorPicker` i komponenty ustawień GPUI Kit. Zapis do pliku JSON | `bc-ui/settings` | P1 |
| SET-21 | Czcionki UI i mono, rozmiar, wysokość linii, gęstość, zaokrąglenia | Mapowanie czcionek do `font.family`, `mono_font.family` i `font.size` w GPUI Kit. Gęstość i interlinia we własnych tokenach. | `bc-theme` | P1 |
| SET-22 | Akcent / motyw per projekt (T3: motywy środowisk, kolory ikon projektów) | Akcent projektu w kontekście okna. Pełny motyw per okno dopiero po potwierdzeniu izolacji kontrolek. | `bc-ui/theme` | P2 |

### K. Zużycie i koszty (USG)

| ID | Funkcja | Projekt w Rust | Moduł | P |
|---|---|---|---|---|
| USG-01 | Tokeny i koszt czytane z lokalnej historii agentów | przyrostowe parsowanie JSONL (`~/.claude/projects`, `~/.codex/sessions`) od zapamiętanego offsetu → agregaty w SQLite | `bc-engine/usage` | P2 |
| USG-02 | Cennik + własne ceny | wbudowany JSON + nadpisania | `bc-engine/usage` | P2 |
| USG-03 | Limity subskrypcji, źródła quota (CLIProxyAPI, HTTP) | zdarzenia adaptera + opcjonalne źródła HTTP | `bc-engine/usage` | P3 |
| USG-04 | Widok usage: dzień/tydzień/miesiąc/kwartał, tokeny/koszt/limity, wykresy | prosty wykres słupkowy jako `canvas` GPUI | `bc-ui/usage` | P2 |
| USG-05 | Zużycie w rozmowie: zajęty kontekst, koszt i tokeny każdej odpowiedzi, limity konta (5 h, tydzień) przy polu wpisywania | Wyłącznie dane z ACP: `usage_update` (zajęty i pełny kontekst, łączny koszt sesji), zużycie tokenów z odpowiedzi tury (`unstable_end_turn_token_usage`), `quota/status` i `quota/status_update` (`unstable_quota`, wysyłane przez adaptery Claude i Codex). Koszt odpowiedzi to przyrost kosztu sesji, zapisany przy przebiegu w SQLite. Koszt nieznany różni się od zerowego. Nie czytamy danych logowania ani lokalnej historii agentów. Obejmuje wskaźnik kontekstu z AGT-15 i koszt tury z TML-20. Wzór: karta szczegółów wątku i `/usage-limits` w T3 Code. | `bc-engine/usage`, `bc-ui/composer` | P1 |

### L. Głos (VOI)

| ID | Funkcja | Projekt w Rust | Moduł | P |
|---|---|---|---|---|
| VOI-01 | Dyktowanie: lokalne modele (whisper), chmura STT, słownik, czyszczenie tekstu, priorytet mikrofonów | `cpal` + `whisper-rs` / API STT. Czyszczenie przez bc-agent/textgen | `bc-platform/speech` | P3 |
| VOI-02 | Czytanie na głos: głosy systemowe, chmura, lokalne (Kokoro), podświetlanie słów | crate `tts` (SAPI/OneCore). Lokalnie `ort` | `bc-platform/speech` | P3 |
| VOI-03 | Pobieranie i zarządzanie lokalnymi modelami mowy | menedżer pobrań z sumami kontrolnymi | `bc-platform/speech` | P3 |

### M. Automatyzacje (AUT)

| ID | Funkcja | Projekt w Rust | Moduł | P |
|---|---|---|---|---|
| AUT-01 | Zadania zaplanowane (cron / jednorazowe): nowy wątek albo wiadomość | crate `cron` + timery tokio. Tabela `scheduled_tasks`. Nadrabianie po uśpieniu | `bc-engine/scheduler` | P3 |
| AUT-02 | Webhooki (HMAC, filtry, deduplikacja/koalescencja) | wymaga publicznego endpointu – lokalnie tylko localhost | `bc-engine/scheduler` | P3 |
| AUT-03 | Workflowy (Labs): trwałe skrypty wielokrokowe | Kroki z jawnej listy dozwolonych operacji i zapis ich wyników. Ograniczenia wznowienia z §6.3. | `bc-engine/scheduler` | P3 |
| AUT-04 | Prompt links: głęboki link wypełniający szkic | protokół `bc://new?prompt=…` + pojedyncza instancja (DSK-02) | `bc-app` | P2 |

### N. Sekrety (SEC)

| ID | Funkcja | Projekt w Rust | Moduł | P |
|---|---|---|---|---|
| SEC-01 | Sekrety w magazynie systemowym (klucze API textgen, SCM, STT) | `SecretStore` używa systemowego magazynu lub ogranicza ważność do sesji. Podstawowa ochrona poświadczeń agentów obowiązuje od M0. | `bc-platform/secrets` | P1 |
| SEC-02 | Referencje 1Password (`op://…`) | `op read` | `bc-platform/secrets` | P3 |
| SEC-03 | Strona sekretów w ustawieniach | lista / usuwanie / test | `bc-ui/settings` | P2 |

### O. Powłoka desktop (DSK)

| ID | Funkcja | Projekt w Rust | Moduł | P |
|---|---|---|---|---|
| DSK-01 | Przywracanie okna i układu paneli po restarcie | `WindowBounds` + `workspace_state` w SQLite | `bc-app` | P1 |
| DSK-02 | Pojedyncza instancja + aktywacja istniejącego okna | Blokada katalogu danych od M0. Aktywacja przez lokalny kanał IPC z weryfikacją użytkownika i ograniczonym zestawem komend. | `bc-app` | P2 |
| DSK-03 | Automatyczna aktualizacja aplikacji z GitHub Releases | Domyślnie kanał stabilny, pobieranie w tle, opis zmian, weryfikacja podpisu, instalacja po wyjściu lub na żądanie i przywracanie poprzedniej wersji (§6.14). | `bc-engine/updates` | P0 |
| DSK-04 | Shim CLI (`bc .` otwiera projekt) | Polecenie `better-code .` z jawną ścieżką. Zachowujemy istniejące systemowe polecenie `bc`. | `bc-app` | P2 |
| DSK-05 | Wykrywanie agentów po starcie z ikony | Ścieżka ustawiona przez użytkownika, katalog instalatora i bezpieczna lista lokalizacji. Import środowiska powłoki po wyborze użytkownika (§6.13). | `bc-platform/process` | P0 |
| DSK-06 | Menu aplikacji, menu kontekstowe | Natywne menu, gdy jest obsługiwane, i menu kontekstowe GPUI Kit. Źródłem operacji jest wspólny rejestr akcji. | `bc-ui` | P1 |
| DSK-07 | WSL (ścieżki, agenci w WSL) | Osobny profil uruchomienia z jawnym tłumaczeniem ścieżek i osobnym testem zgodności. | `bc-platform/process` | P3 |
| DSK-08 | Uprawnienia systemowe (mikrofon, ekran na macOS) | Systemowe pytanie o uprawnienia dopiero przy użyciu danej funkcji. Odmowa wyłącza tę funkcję. | `bc-platform` | P3 |
| DSK-09 | Ekran powitalny/onboarding (instalacja i logowanie agentów, import) | Pełny ekran powitalny i import. Podstawowa instalacja i logowanie dostępne już w M1 przez AGT-22 i AGT-31. | `bc-app` | P2 |
| DSK-10 | Zamykanie sesji i sprzątanie procesów | `ProcessSupervisor` zarządza procesami dla każdej sesji, dialogiem zamknięcia i procedurą po awarii (§6.13). | `bc-platform/process` | P0 |

### P. Diagnostyka i utrzymanie (DIA)

| ID | Funkcja | Projekt w Rust | Moduł | P |
|---|---|---|---|---|
| DIA-01 | Logi aplikacji z asynchronicznym zapisem | `tracing` z filtrowaniem danych wrażliwych przed zapisem, rotacją i ograniczonym buforem. | `bc-app` | P0 |
| DIA-02 | Strona diagnostyki (wersje, ścieżki, stan providerów, eksport logów) | strona ustawień | `bc-ui/settings` | P2 |
| DIA-03 | Storage: rozmiary i czyszczenie (blob store, stare zdarzenia, worktree) | zadanie `StorageCleanup` | `bc-store` | P2 |
| DIA-04 | Migracje trwałego stanu i odtwarzanie indeksów pochodnych | Migracje wersjonowane, kopia i test aktualizacji na dysku. FTS oraz indeksy odbudowujemy z tabel, których nie usuwamy wraz z dziennikiem. | `bc-store` | P0 |
| DIA-05 | Telemetria / OTEL | Lokalne liczniki. Opcjonalny eksport tylko po wyborze użytkownika. | `bc-app` | P3 |
| DIA-06 | Pomiar wydajności (czas klatki, wolne zadania) | licznik klatek + ostrzeżenie `tracing` przy klatce > 16 ms | `bc-app` | P1 |

---

## 5. Wykluczone (zdalne / wieloklienckie)

| ID | Funkcja T3 | Powód wykluczenia |
|---|---|---|
| EXC-01 | Zdalny dostęp do serwera (klient łączy się przez WS z innej maszyny) | zdalne |
| EXC-02 | T3 Connect / cloud | zdalne |
| EXC-03 | Linked environments (`t3_environment_link(s)`, `t3_environment_*`) | zdalne |
| EXC-04 | Handoff wątku na inną maszynę (`t3_thread_handoff`) | zdalne |
| EXC-05 | Hosty SSH, Tailscale | zdalne |
| EXC-06 | Parowanie urządzeń / hosted pairing, kody parowania | wieloklienckie |
| EXC-07 | Guest share (linki dla gości) | wieloklienckie |
| EXC-08 | Aplikacja mobilna | wieloklienckie |
| EXC-09 | Synchronizacja stanu między wieloma klientami | wieloklienckie |
| EXC-10 | Autoryzacja serwera (dostęp, tokeny, Clerk) | zdalne |
| EXC-11 | Obsługa rozjazdu wersji klient–serwer (version skew) | w jednym procesie nie istnieje |
| EXC-12 | Custom frontend / wybór frontendu w desktopie | wynika z architektury web |
| EXC-13 | Zdalne aktualizacje serwera | zdalne |
| EXC-14 | Telemetria do T3 | nie nasza |
| EXC-15 | Wejście „outside agents” przez CLI `t3 thread` do zdalnego serwera | zdalne (lokalnie zastępuje to DSK-04 + TOOL-07) |
| EXC-16 | Środowiska per maszyna (environment themes, environment preferences) | zdalne |

---

<a id="architektura"></a>

## 6. Architektura docelowa w Rust

### 6.1 Od kliknięcia do wyniku

```text
Główny wątek GPUI                      Usługi lokalne
┌────────────────────┐                ┌─────────────────────────────┐
│ Workspace okna     │  polecenie     │ bc-engine                   │
│ czat, pliki, diff  ├─────────────►  │ kolejka i reguły bc-core   │
│ wybór motywu       │  odczyt/zmiana │ porty do zapisu i operacji │
│ stan widoku        │ ◄─────────────┤ subskrypcje według wątku    │
└────────────────────┘                └───────┬────────┬────────┬──┘
                                             │        │        │
                                       bc-store  bc-agent  bc-platform
                                          SQLite    ACP     pliki, Git,
                                          pliki     stdio   procesy, OS
                                                     │
                                      Claude Code / Codex / Kilo Code
```

Schemat pokazuje przepływ wywołań. Kierunek zależności w Cargo określa §6.2. `bc-app` składa implementacje i zarządza ich czasem życia.

1. Widok wysyła `SendMessage { command_id, thread_id, expected_revision, body, attachments }`. Nowa próba tej samej komendy zachowuje identyfikator. Świadome ponowne wysłanie tworzy nowy.
2. Silnik sprawdza uprawnienia, rewizję i aktywną turę. `bc-core` wyznacza zmianę stanu i operacje do wykonania. Czas oraz identyfikatory pochodzą z zewnątrz.
3. Pojedynczy moduł zapisujący w SQLite zatwierdza zmianę, wynik komendy i zadania (§6.3). Dopiero wtedy widok otrzymuje potwierdzenie przyjęcia. Utrata połączenia nie usuwa szkicu przed potwierdzeniem.
4. Wykonawca pobiera zadanie po zatwierdzeniu transakcji i otwiera lub wykorzystuje istniejącą sesję. Aktualizacje przychodzą z identyfikatorem wątku, tury i generacji procesu. Stare wyniki nie mogą trafić do nowej tury.
5. Fragmenty tekstu trafiają partiami do UI i okresowo do bazy. Przed zapisem końca tury silnik opróżnia bufor tekstu. Stan terminalny jest trwały. Dalsze obliczanie diffu ma własny status.

**Trzy rodzaje komunikacji.** `dispatch` zwraca jedno potwierdzenie komendy, `query` daje stronę danych, `subscribe` dostarcza zmiany. UI nie dostaje połączenia SQLite, obiektu agenta ani dowolnego dostępu do systemu. W drugą stronę nie przekazujemy `Entity`, `Window` i referencji do widoków.

**Spójność przy otwieraniu wątku.** Najpierw subskrypcja i buforowanie, następnie spójny odczyt strony z rewizją `r`. Pomijamy wiadomości już zawarte w odczycie. Zmiana zawiera `from_revision` i `to_revision`. Luka lub przepełnienie kolejki oznacza odświeżenie strony i stanów oczekujących zgód. Pozycja wpisu `seq` jest stała, jego treść może zmienić rewizję. Zamknięcie widoku zwalnia subskrypcję, bez kończenia aktywnej tury.

### 6.2 Workspace Cargo i granice zmian

**Zaczynamy od jednej biblioteki `bc-core`.** Następne pakiety powstają z pierwszym rzeczywistym użyciem. W obrębie pakietu używamy modułów `pub(crate)` i małego publicznego API. Osobny pakiet ma uzasadnienie, gdy izoluje zależność systemową, oddziela testy, umożliwia użycie w drugim miejscu lub skraca zmierzony czas budowania.

| Pakiet | Co do niego należy | Dozwolone bezpośrednie zależności wewnątrz workspace |
|---|---|---|
| `bc-core` | Typowane ID, cykl tury, reguły wątków, decyzje i błędy domenowe | brak |
| `bc-engine` | `EngineHandle`, komendy i odczyty, porty, procesy robocze Tokio, kolejki, polityka uprawnień, ustawienia | `bc-core` |
| `bc-store` | Implementacja portu zapisu, migracje SQLite, indeksy i duże załączniki | `bc-engine`, `bc-core` |
| `bc-platform` | Implementacje dostępu do plików, ścieżek, Git CLI, procesów, PTY i magazynu sekretów | `bc-engine`, `bc-core` |
| `bc-agent` | Adapter ACP, instalator, profile i testy kontraktu. Proces uruchamia przez wstrzyknięty port | `bc-engine`, `bc-core` |
| `bc-theme` | Wersjonowany format, walidacja, dziedziczenie i wyliczenie palety. Bez GPUI i bez dostępu do dysku | brak |
| `bc-ui` | GPUI Kit, adapter motywu, układ, panele, rejestry widoków, stan okna | `bc-engine`, `bc-core`, `bc-theme` |
| `bc-app` | Plik wykonywalny, start i zamykanie, składanie usług, okna, integracje systemowe wymagające głównego wątku | powyższe i włączone adaptery |
| `bc-mcp` od M4 | Transport serwera MCP, uwierzytelnianie, wywołania przez ograniczony uchwyt silnika | `bc-engine`, `bc-core` |

Port to mały interfejs operacji potrzebnych wywołującemu. Na przykład `bc-engine` definiuje `StateStore::commit(batch)` i `AgentDriver::open(request)`. `bc-store` i `bc-agent` implementują je, a `bc-app` przekazuje je konstruktorowi silnika. Silnik nigdy nie importuje własnych adapterów. Typy SDK ACP, SQLite i GPUI kończą się w modułach integracji. Nie dokładamy interfejsu do każdej funkcji.

Przy rozroście `bc-ui` najpierw wydzielamy kontrakty paneli i wspólne kontrolki, później widoki czatu, kodu i terminala. Łączy je `bc-app`. Analogicznie można oddzielić `bc-platform/git` lub `bc-agent/acp`. Powodem nie jest sama liczba linii kodu.

### 6.3 Trwały stan, współbieżność i awarie

- `ProjectId` grupuje zero lub więcej `RepoId`. `WorkspaceId` opisuje zestaw konkretnych katalogów roboczych. Wątek ma stabilny `ThreadId`, tura własny `RunId`. Okno GPUI i katalog roboczy są odrębnymi pojęciami.
- Jedna aktywna tura na wątek, następne prompty w trwałej kolejce. Różne projekty pracują równolegle. Dwa wątki ze wspólnym katalogiem współdzielą kolejkę zapisów i punktów kontrolnych. Dla niezależnych równoległych edycji oferujemy osobne worktree.
- Sekcja decyzyjna jest krótka. Osobny wątek obsługuje synchroniczny zapis `rusqlite`. Operacje Git, sieciowe, logowanie i oczekiwanie na użytkownika są poza transakcją. Widoki otrzymują zmiany po zatwierdzeniu. Nieudany zapis nie może uruchomić agenta.
- Utrata procesu, anulowanie, błąd agenta i pomyślne zakończenie pozostają rozróżnialne. Wstrzymujemy kolejkę wątku po niepewnym wyniku do czasu decyzji użytkownika. Przy zamykaniu odrzucamy nowe zadania, kończymy prośby o zgodę, zatrzymujemy procesy i zapisujemy ostatni stan.

```text
W jednej transakcji
  odszukaj command_id i sprawdź zgodność treści oraz zakresu
  duplikat → zwróć zapisany wynik bez wyznaczania nowej decyzji
  sprawdź rewizję, zastosuj zmianę stanu, zwiększ rewizję
  zapisz ograniczony dziennik zmian, zadania i potwierdzenie
Po zatwierdzeniu
  zwróć wynik, powiadom subskrybentów i obudź wykonawcę
```

Wykonawca odczytuje także zadania pozostałe po restarcie. Rezerwacja zadania ma termin, identyfikator próby i właściciela. Wynik przyjmujemy tylko dla bieżącej próby. Unikalny `command_id` chroni transakcję lokalną, ale nie gwarantuje jednokrotnego wykonania zewnętrznego polecenia.

[Pierwszy fragment rdzenia](../crates/bc-core/src/run.rs) opisuje przejścia `Running → Cancelling → Finished` i wynik `Interrupted`. Uchwyt sesji musi powiązać zdarzenie z właściwym `RunId` przed przekazaniem go do rdzenia. Po zakończeniu procesu najpierw odczytujemy pozostałe ramki stdout z ograniczonym czasem oczekiwania. `ProcessLost` zgłaszamy dopiero przy braku ostatecznego wyniku. Dzięki temu poprawna ostatnia odpowiedź nie ginie w wyścigu z informacją o zamknięciu procesu.

| Po utracie procesu | Zachowanie |
|---|---|
| Odczyt stanu Git, indeksowanie, odświeżenie plików | Ponów z ograniczeniem liczby prób i opóźnieniem. |
| Utworzenie worktree, zapis referencji lub pliku | Sprawdź oczekiwaną ścieżkę, identyfikator obiektu lub wersję. Przy rozbieżności pokaż konflikt. |
| Wysłany albo potencjalnie wysłany prompt, skrypt, commit lub push | Oznacz wynik jako niepewny. Sprawdź stan zewnętrzny, pokaż użytkownikowi możliwe działania. Bez automatycznej powtórki. |
| Zgoda lub zatrzymanie powiązane z utraconą sesją | Unieważnij prośbę. Nie przenoś odpowiedzi do kolejnej sesji. |

Po przycięciu dziennika da się odbudować indeks wyszukiwania z zapisanych wiadomości. Utracone wiadomości wymagają kopii danych. Cofnięcie plików i cofnięcie rozmowy są odrębnymi operacjami.

<a id="acp"></a>

### 6.4 Agenci od dnia 0

Podstawą jest [ACP v1](https://agentclientprotocol.com/protocol/v1/initialization) po stdio i [SDK w Rust](https://docs.rs/agent-client-protocol/latest/agent_client_protocol/). V2 Preview otrzymuje osobne mapowanie i testy zgodności przed włączeniem. Format komunikacji z agentem pozostaje szczegółem adaptera.

**Dystrybucje sprawdzone w [rejestrze ACP](https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json) 12 grudnia 2026 r.** To przykłady do testu zgodności. Wersję dopuszczoną do instalacji ustalamy po sprawdzeniu konkretnego wydania.

| Profil | Windows x86_64 | macOS arm64 i Linux x86_64 GNU | Co potwierdzić |
|---|---|---|---|
| Claude Code · `claude-acp` | Wpis npm `@agentclientprotocol/claude-agent-acp` | Archiwum właściwe dla platformy lub ten sam pakiet npm | [Adapter Claude](https://github.com/agentclientprotocol/claude-agent-acp) i logowanie w kontekście aplikacji. Inne kanały dystrybucji mogą oferować dodatkowe binaria. |
| Codex · `codex-acp` | `@agentclientprotocol/codex-acp` | Ten sam pakiet npm | [Adapter Codex](https://github.com/agentclientprotocol/codex-acp) zawiera zależność od Codexa. Zweryfikować uruchomienie jej pliku dla danego CPU oraz dostępne metody logowania. |
| Kilo Code · `kilo` | `kilo.exe` z argumentem `acp` | `kilo` z argumentem `acp` | Sprawdzić sumę archiwum, format ZIP lub tar.gz, prawo wykonania oraz dostępność modelu. |

**Instalacja.** Dopuszczamy jawnie wybraną lokalną instalację lub manifest zatwierdzonych dystrybucji z wersją, platformą i sumą. Rejestr jest katalogiem do wyszukiwania. Aktualizacja katalogu sama nie uruchamia nowego kodu. Pokazujemy źródło i wersję przed instalacją. Dla archiwów weryfikujemy zaufany skrót, rozmiar i ścieżki, odrzucamy wyjścia poza katalog oraz podejrzane dowiązania. Instalujemy w osobnym katalogu wersji. Aktywny profil zmieniamy po udanym teście połączenia, zachowując poprzednią wersję.

**Znane obejścia dla Kilo Code (7.8.32, sprawdzone 12 grudnia 2026 r.).** Profil Kilo w `bc-agent` ma dwa ustawienia, które usuwają zawieszanie się `session/prompt`:

- `KILO_CLIENT=acp` w środowisku procesu agenta (tylko gdy użytkownik nie ustawił własnej wartości). Bez tego Kilo udostępnia modelowi własne narzędzie pytań i czeka na odpowiedź, której ACP nie przekaże. Tak samo robi T3 Code ([pingdotgg/t3code#40123](https://github.com/pingdotgg/t3code/pull/40123)).
- **Keepalive stdin na Windows.** Przy każdym kroku modelu Kilo uruchamia `git config --get remote.origin.url` z odziedziczonym potokiem stdin ACP. Na synchronicznym potoku Windows proces `git` czeka, aż oczekujący odczyt Kilo się zakończy, czyli do następnej linii od klienta ([Kilo-Org/kilocode#10768](https://github.com/Kilo-Org/kilocode/issues/10768), poprawka upstream w [#15374](https://github.com/Kilo-Org/kilocode/pull/15374) jeszcze nie wydana). Podczas aktywnej tury co 300 ms wysyłamy pustą linię. Pustą linię odczytuje Kilo i ją ignoruje. Wszystkie zapisy do stdin przechodzą przez jeden wątek, który przyjmuje tylko kompletne linie, więc keepalive nie może wejść w środek wiadomości JSON-RPC (test `keepalive_never_splits_a_message`). Obejście `.kilo/config.json` z `project.id` też działa, ale zapisuje plik w repozytorium użytkownika, a `KILO_CONFIG` ani `KILO_CONFIG_CONTENT` nie pomagają. Usuniemy keepalive, gdy przypięta wersja Kilo będzie zawierać poprawkę.
- Gdy Kilo przywróci jako domyślny model do obrazów (`kilo/google/gemini-3-pro-image`), wybieramy `kilo/kilo-auto/free`. Darmowy model potrzebuje około 45 s na krok, co mieści się w 120-sekundowym limicie bezczynności.


Dla npm sprawdzamy Node i obsługiwaną wersję, instalujemy w prywatnym katalogu z przypiętym drzewem zależności i kontrolą integralności. Start z już zainstalowanego pakietu nie pobiera `latest` i nie szuka modułów w repozytorium projektu. Błąd jednego profilu nie blokuje pozostałych. Bez internetu użytkownik nadal otworzy historię i pliki. Dostęp do modelu zależy od wybranej usługi.

#### Przebieg sesji

1. Nadzorca uruchamia proces, podłącza strumienie i nadaje generację sesji. Na stdout oczekujemy wyłącznie ramek JSON-RPC, stderr jest stale odbierany z limitem i filtrowaniem. Osobne limity na rozmiar ramki, start, bezczynność i zamykanie.
2. `initialize` negocjuje wersję oraz możliwości obu stron. Funkcje plików i terminala deklarujemy tylko przy gotowej implementacji i wybranym zakresie. Nieobsługiwana wersja daje jednoznaczny komunikat.
3. [Logowanie](https://agentclientprotocol.com/protocol/v1/authentication) przebiega według typu metody. Sama lista `authMethods` nie mówi, czy konto jest aktywne. Obsługujemy brak logowania, wygaśnięcie oraz anulowanie. Poświadczenia obsługuje agent lub magazyn systemu.
4. [Otwarcie sesji](https://agentclientprotocol.com/protocol/v1/session-setup) przez `session/new` z bezwzględnym `cwd` i zatwierdzoną listą `mcpServers`. Przy `session/load` sprawdzamy zgodność agenta, konta, katalogu i `loadSession`. Odtwarzaną historię składamy osobno. Po dopasowaniu stabilnych ID łączymy ją z lokalną historią. Przy niejednoznaczności zachowujemy oddzielny widok zamiast dublować wiadomości.
5. [Opcje sesji](https://agentclientprotocol.com/protocol/v1/session-config-options) mają pierwszeństwo przed starszymi trybami. `session/set_config_option` oraz aktualizacje sesji zwracają aktualny zestaw opcji. Nieznane pola zachowują neutralną prezentację. UI pokazuje wyłącznie dostępne operacje.
6. `session/prompt` rozpoczyna turę. Odbiornik nadal obsługuje `session/update`, zgody i żądania klienta. `tool_call_update` scala pola według `(session_id, tool_call_id)`. Brak pola w aktualizacji nie usuwa poprzedniej wartości. Wyświetlamy jedynie treść przekazaną przez agenta do prezentacji.
7. [Stop w ACP v1](https://agentclientprotocol.com/protocol/v1/prompt-turn) wysyła powiadomienie `session/cancel`. Oczekujące prośby o zgodę dostają `cancelled`. Przyjmujemy końcowe aktualizacje do wyniku pierwotnego `session/prompt`. Potwierdzeniem jest `stopReason=cancelled`. Gdy agent zakończył wcześniej, zachowujemy rzeczywisty wynik. Utrata procesu przed odpowiedzią oznacza przerwanie bez potwierdzenia anulowania.

**Kontrakt wewnętrzny** jest niezależny od SDK. Poniżej zakres odpowiedzialności, bez narzucania sygnatur niestabilnego API.

```text
AgentDriver.open(profile, scope)    → SessionHandle + strumień AgentEvent
SessionHandle.start(run, input)     → przyjęcie do wysyłki
SessionHandle.respond(id, choice)   → odpowiedź na konkretne żądanie
SessionHandle.cancel(run)           → rozpoczęcie zatrzymania
AgentEvent                          → OptionsChanged, TextChunk, ItemUpdated,
                                      PermissionRequested, TurnEnded, Disconnected
```

Czytnik, zapis ramek i oczekiwanie na wynik żądania działają współbieżnie. Mapa żądań oczekujących ma klucz złożony z generacji i identyfikatora JSON-RPC. Anulowanie i odpowiedzi na zgody mają wydzieloną przepustowość. Połączenie SDK wymagające pojedynczego wątku można utrzymać w lokalnym zadaniu i przekazywać na zewnątrz wyłącznie komunikaty `Send`. Pierwsza wersja izoluje procesy według sesji, z limitem liczby aktywnych procesów.

**Subagenci (AGT-17, THR-22).** Protokół ACP opisuje [subagentów jako sesje podrzędne](https://agentclientprotocol.com/protocol/v1/subagents). Klient zgłasza `clientCapabilities.subagents: {}`, a agent ogłasza każdą sesję przez `subagent_update` w sesji nadrzędnej. Wiadomości, narzędzia i prośby o zgodę przychodzą potem z identyfikatorem sesji podrzędnej. Przypięte adaptery Claude i Codex to obsługują, a używany schemat ACP 1.25.0 ma potrzebne typy. Dopóki nie zgłaszamy tej możliwości, subagent jest zwykłym wierszem narzędzia. Kod ACP Kilo Code 7.8.32 nie ma sesji podrzędnych, więc tam zostaje wiersz narzędzia.

- Historię każdej sesji podrzędnej zapisujemy osobno, z odnośnikiem do rodzica. Subagent może mieć własnych subagentów.
- Prośba o zgodę trafia do kolejki rozmowy nadrzędnej i mówi, który subagent o nią prosi.
- Do subagenta nie można pisać, bo protokół zabrania `session/prompt` dla sesji podrzędnej. Zatrzymać można go tylko wtedy, gdy zgłosił `capabilities.cancel`. Stop w rozmowie nadrzędnej zatrzymuje całą turę.
- Po `session/load` poprzedni stan subagentów jest nieaktualny, dopóki agent nie przyśle nowego `subagent_update`.

**Jak robi to T3 Code** (przejrzane 17 grudnia 2026 r., rewizja `e9c1dd5`). T3 ma dwa rodzaje subagentów. Własnych subagentów dostawcy pokazuje tylko do odczytu. Delegowanie przez `delegate_task` tworzy pełny wątek potomny z własnym polem wiadomości (u nas TOOL-06). Z pierwszego rodzaju bierzemy:

- **Polecenie subagenta.** Przychodzi jako `session_message` w sesji podrzędnej i staje się jej pierwszą wiadomością ([subagentSessions.ts](https://github.com/pingdotgg/t3code/blob/e9c1dd543ad045798efcc38120816db069d1c104/packages/provider-acp-registry/src/server/subagentSessions.ts)). Wiadomość wysłaną przez samego subagenta trzeba odróżnić.
- **Kolejność zdarzeń.** T3 przechowuje zdarzenia sesji podrzędnej, które wyprzedziły jej ogłoszenie, i łączy subagenta z wywołaniem narzędzia, które go uruchomiło ([adapter.ts](https://github.com/pingdotgg/t3code/blob/e9c1dd543ad045798efcc38120816db069d1c104/packages/provider-acp/src/server/adapter.ts)). Subagent może też pracować dłużej niż tura rodzica.
- **Wiersz w rozmowie.** Ikona, nazwa, bieżąca czynność albo wynik w jednej linii, czas i stan. Przy prośbie o zgodę wiersz pokazuje „Czeka na zgodę”. Kilku subagentów tworzy grupę „Uruchomiono 3 subagentów” ([V2LifecycleRow.tsx](https://github.com/pingdotgg/t3code/blob/e9c1dd543ad045798efcc38120816db069d1c104/apps/web/src/components/chat/V2LifecycleRow.tsx)).
- **Wejście do środka.** Kliknięcie otwiera kartę w prawym panelu, a Cmd/Ctrl+klik główny widok. Zamiast pola wiadomości jest pasek z modelem, wysiłkiem, stanem, czasem i przyciskiem „Otwórz rozmowę nadrzędną” ([ProviderSubagentBar.tsx](https://github.com/pingdotgg/t3code/blob/e9c1dd543ad045798efcc38120816db069d1c104/apps/web/src/components/chat/ProviderSubagentBar.tsx)).
- **Panel subagentów.** Drzewo do trzech poziomów wcięcia, podsumowanie „2 pracuje · 1 gotowy”, podgląd postępu lub wyniku, czas i przycisk Stop ([ThreadSubagentsPanel.tsx](https://github.com/pingdotgg/t3code/blob/e9c1dd543ad045798efcc38120816db069d1c104/apps/web/src/components/chat/ThreadSubagentsPanel.tsx)).

U nas zapis i rysowanie mają być lżejsze: tekst subagentów łączymy przed zapisem, a otwarta rozmowa rodzica rysuje tylko wiersze, nie całe historie.

**Instrukcje i narzędzia projektu (AGT-34).** Aplikacja uruchamia agenta w katalogu projektu, a pliki repozytorium czyta sam program dostawcy. Stan ustalony 17 grudnia 2026 r. z kodu i dokumentacji, bez próby z modelem:

| Agent | Instrukcje | Skille i pozostałe |
|---|---|---|
| Claude (adapter 0.117.1, Claude Code 2.1.341) | `CLAUDE.md`, a gdy go nie ma, [`AGENTS.md`](https://code.claude.com/docs/en/memory) (od 2.1.277) | Adapter wczytuje ustawienia użytkownika, projektu i lokalne, czyli `.claude/`. Działanie `.mcp.json` do sprawdzenia. |
| Codex | `AGENTS.md`. Samego `CLAUDE.md` nie czyta (do sprawdzenia), co właściciel uznał za wystarczające | Skille i komendy zgłasza adapter. |
| Kilo Code 7.8.32 | [`AGENTS.md`, a gdy go nie ma, `CLAUDE.md`](https://github.com/Kilo-Org/kilocode/blob/v7.8.32/packages/opencode/src/session/instruction.ts) | Skille z `.claude/`, `.agents/` i `.kilo/`. `--pure` wyłącza tylko zewnętrzne wtyczki. |

Znana luka: z kluczem API wpisanym w aplikacji ustawiamy dla Kilo `KILO_DISABLE_PROJECT_CONFIG`, żeby repozytorium nie przekierowało klucza na obcy adres. Ta sama zmienna wyłącza `AGENTS.md` projektu. Trzeba przekazać instrukcje inaczej, bez zdejmowania tej ochrony.

### 6.5 Narzędzia MCP i uprawnienia

Rozdzielamy dwa kierunki. Agent może **korzystać z serwerów skonfigurowanych przez użytkownika** przez `mcpServers`. Może też **wołać narzędzia naszej aplikacji**, jeśli wystawimy je przez `bc-mcp`. Pierwszy przypadek nie wymaga uruchomienia w aplikacji pełnego klienta wszystkich serwerów.

- Każde narzędzie deklaruje stabilny identyfikator, wersję, schemat wejścia i wyjścia, poziom dostępu, limit czasu i rozmiar wyniku. `register<T: Tool>` opakowuje typowaną implementację w jednorodny interfejs wywołania. Rejestr odrzuca zduplikowane identyfikatory oraz brak polityki dostępu.
- `ToolScope` wynika z uwierzytelnionej sesji i obejmuje projekt, katalog roboczy, wątek, listę operacji i termin ważności. Argumenty agenta nie rozszerzają tego zakresu. Silnik sprawdza uprawnienia również dla komend z UI i harmonogramu.
- Pierwszy transport lokalny to proces pośredniczący stdio uruchomiony przez agenta, który łączy się z aplikacją przez chroniony kanał IPC użytkownika. Jednorazowe dane inicjujące przekazujemy przez prywatny kanał lub ograniczony plik dostępny dla użytkownika, poza argumentami procesu. Unieważniamy je przy pierwszym użyciu lub wygaśnięciu. Most kończy pracę po zamknięciu sesji.
- Alternatywą jest [Streamable HTTP](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports) po negocjacji. Tylko adres pętli zwrotnej, weryfikacja `Origin` i hosta, uwierzytelnianie każdego żądania i unieważnienie uprawnień po zamknięciu sesji. Przypinamy wersję protokołu, testujemy zgodność przed aktualizacją.
- `ToolResultViewRegistry` korzysta z tożsamości serwera, nazwy narzędzia i wersji schematu. Zewnętrzny serwer nie może wywołać uprzywilejowanego widoku przez samą nazwę `html_render` lub `request_secret`. Nieznane wyniki mają ograniczony, tekstowy podgląd.

### 6.6 Okna, panele i podgląd HTML

`Workspace` zarządza układem, fokusem i nawigacją jednego okna. Moduły rejestrują fabryki paneli i zakładek po stabilnym kluczu. Na granicy rejestru używamy wymazanego typu widoku GPUI i prostych operacji na uchwycie. Wewnątrz modułu zostają konkretne `Entity<T>`. Nie zakładamy, że każdy trait GPUI da się umieścić w `dyn Panel`.

| Odpowiedzialność | Właściciel |
|---|---|
| Trwały stan projektu, wątku, tury i prośby o zgodę | Silnik, osobno dla każdego identyfikatora |
| Bieżący tekst pliku, rewizja i stan zapisu | Jeden dokument na plik w katalogu roboczym, współdzielony przez zakładki |
| Kursor, zaznaczenie, przewinięcie i fokus | Lokalny stan każdego widoku |
| Położenie paneli, lista kart i aktywna karta | Wersjonowany układ okna, ignorowanie niedostępnych paneli przy odtwarzaniu |
| Akcje i skróty | Fabryka funkcji rejestruje akcje i konteksty. Menu, paleta i klawiatura wywołują tę samą akcję. |

Czat i Kod to dwa układy. Zmiana układu zachowuje szkic, aktywną turę i niezapisane pliki. Akcję zamknięcia karty można wstrzymać na czas zapisu lub decyzji użytkownika. Przy zamykaniu ostatniego okna stosujemy zasady danego systemu i respektujemy aktywne sesje.

**HTML jest opcjonalny.** Podstawowa kompilacja działa bez Wry i bibliotek WebKitGTK. `PreviewHost` wybiera tryb osadzony, osobne okno lub bezpieczny widok źródła z kopiowaniem. [GPUI WebView](https://github.com/longbridge/gpui-kit/tree/main/crates/webview) i [Wry](https://docs.rs/wry/latest/wry/) mają różne ograniczenia. W tej integracji na natywnym Waylandzie nie wymagamy osadzania HTML. Czat i podgląd zmian muszą działać również bez XWayland.

- Nie tworzymy kontrolek przeglądarki podczas renderowania i obsługi strumienia. Testujemy koszt startu i ponowne wejście do pętli komunikatów. Dopiero pomiar uzasadnia pulę, a jej rozmiar jest ograniczony na okno.
- HTML od agenta, przeglądarka użytkownika i MCP Apps mają oddzielne konteksty. Dla HTML domyślnie blokujemy połączenia, odczyt lokalnych plików, nawigację, pobieranie i okna potomne. CSP uzupełniamy ograniczeniami hosta. Brak egzekwowalnej izolacji oznacza widok źródła.
- Most widoku dopuszcza wyłącznie określone wiadomości, np. zmianę rozmiaru z limitem i identyfikatorem generacji. Sekrety i wywołania silnika są niedostępne dla skryptów strony. Zewnętrzny adres HTTP(S) wymaga działania użytkownika. Zmiana motywu przekazuje tylko zatwierdzone tokeny.

**Urządzenia (PNL-12).** Panel „Urządzenie” pokazuje na żywo ekran symulatora lub emulatora. Przyjmuje kliknięcia, przeciąganie, klawiaturę, przycisk ekranu głównego i obrót, robi zrzuty oraz instaluje i uruchamia aplikację. Lista obejmuje urządzenia już utworzone w Xcode i Android Studio. Samych Xcode i Android SDK aplikacja nie pobiera. Gdy ich brakuje, mówi, co zainstalować.

- **Jak robi to T3 Code.** T3 sam nie obsługuje symulatorów. Pobiera z npm [expo-device-hub](https://github.com/expo/expo-device-hub) 0.26.1 (MIT, ok. 78 MB, wymaga Node.js), a do sterowania przez agenta `agent-device` 0.22.0 ([DeviceToolchain.ts](https://github.com/pingdotgg/t3code/blob/e9c1dd543ad045798efcc38120816db069d1c104/apps/server/src/device/DeviceToolchain.ts)). W środku są `serve-sim` dla iOS i `serve-emu` dla Androida (oba Apache 2.0). Obraz jest kodowany do H.264, idzie przez lokalny serwer i jest dekodowany w przeglądarce. Android wymaga dodatkowo `ffmpeg`.
- **Co robimy inaczej.** Okno jest natywne, więc pomijamy Node.js, kodowanie wideo, serwer i `ffmpeg`. To ma dać mniejsze opóźnienie i zużycie procesora, ale potwierdzi to dopiero pomiar w PNL-12a. Układ panelu i zestaw funkcji bierzemy z T3.
- **iOS (tylko macOS).** [serve-sim](https://github.com/EvanBacon/serve-sim) pokazuje sprawdzoną drogę: `SimulatorKit` oddaje ekran jako wspólną pamięć (`IOSurface`), a dotyk idzie przez kanał HID symulatora. Na macOS GPUI rysuje `CVPixelBuffer` bezpośrednio (`paint_surface`), ale tylko w formacie NV12, więc klatkę BGRA trzeba przeliczyć na karcie graficznej. To prywatne biblioteki Apple, dlatego działają w osobnym procesie pomocniczym i mogą wymagać poprawek po nowej wersji Xcode. Według opisu `serve-sim` w Xcode 27 klawiatura wymaga widocznego okna Device Hub i zgody na Dostępność.
- **Android (macOS i Windows).** Emulator udostępnia lokalne gRPC: `streamScreenshot` ze wspólną pamięcią i `sendTouch`. `adb` służy do instalacji i uruchamiania. Na Windows `paint_surface` w GPUI niczego nie rysuje, więc klatki przekazujemy jako obrazy; koszt do zmierzenia, razem z WHPX. Telefon podłączony kablem wymaga `scrcpy` i dekodera wideo, dlatego zostaje na później.
- **Sterowanie.** `xcrun simctl` i `emulator`/`adb` dają listę urządzeń, start, wyłączenie, zrzut, tryb ciemny, rozmiar tekstu i lokalizację.
- Obraz trafia do widoku z ograniczoną kolejką klatek, a ukryty panel nie pobiera obrazu. Zamknięcie aplikacji nie wyłącza urządzenia, którego sama nie uruchomiła.
- Narzędzia agenta `device_*` powstają po serwerze MCP aplikacji (§6.5) i wymagają zgody użytkownika.

### 6.7 Ustawienia i zaufanie

Kolejność od najsłabszej warstwy to wbudowane wartości → dozwolone pola `.better-code.json` → preferencje użytkownika → lokalne ustawienia użytkownika dla projektu. Import `t3.json` odbywa się jawnie, z podglądem różnic. Ustawienia pokazują źródło wybranej wartości i umożliwiają reset pojedynczego pola.

Od 17 grudnia 2026 r. działa to dla modelu, wysiłku i trybu nowych rozmów (`bc_engine::defaults`). Ostatni wybór użytkownika w innej rozmowie to zapamiętany stan, a nie ustawienie, więc plik projektu jest od niego ważniejszy. Preferencje użytkownika to `agents` i `projects.<folder>.agents` w `settings.json`. Z pliku projektu przyjmujemy tylko tryby, w których agent niczego nie zmienia: `plan` (Claude) i `read-only` (Codex). Kilo nie ma takiego trybu, bo projekt może sam zdefiniować jego tryby.

Otwarcie obcego folderu pozwala oglądać pliki w trybie ograniczonym. Nie uruchamiamy automatycznie agentów, skryptów, serwerów MCP, poleceń Git zależnych od lokalnej konfiguracji ani narzędzi znalezionych w katalogu projektu. Konfiguracja repozytorium nie może wybrać binarki agenta, włączyć pełnego dostępu ani odczytać sekretów ze środowiska. Zmiana wykonywalnej konfiguracji wymaga ponownego zaufania do tej wersji.

[Model zaufania ACP](https://agentclientprotocol.com/protocol/v1/security) pozostawia procesowi jego uprawnienia systemowe. Kontrola żądań klienta chroni operacje obsługiwane przez aplikację. Dla silniejszej izolacji trzeba dobrać ograniczenia procesu na konkretnym systemie lub osobne środowisko. Worktree oddziela zmiany w Git, ale sam nie ogranicza dostępu do plików.

### 6.8 Dane, dokumenty i Git

`AppPaths` rozwiązuje katalogi na podstawie systemu. Poniższe nazwy to proponowany układ aplikacji. Baza pozostaje lokalna, także gdy projekt znajduje się na dysku sieciowym.

| Katalog | Windows | macOS | Linux według [XDG](https://specifications.freedesktop.org/basedir/latest/) |
|---|---|---|---|
| `config` | `%APPDATA%/BetterCode` | `~/Library/Application Support/BetterCode/config` | `$XDG_CONFIG_HOME/better-code` lub `~/.config/better-code` |
| `data` | `%LOCALAPPDATA%/BetterCode/data` | `~/Library/Application Support/BetterCode/data` | `$XDG_DATA_HOME/better-code` lub `~/.local/share/better-code` |
| `state` | `%LOCALAPPDATA%/BetterCode/state` | `~/Library/Application Support/BetterCode/state` | `$XDG_STATE_HOME/better-code` lub `~/.local/state/better-code` |
| `cache` | `%LOCALAPPDATA%/BetterCode/cache` | `~/Library/Caches/BetterCode` | `$XDG_CACHE_HOME/better-code` lub `~/.cache/better-code` |

`config` zawiera ustawienia, skróty, schematy i motywy. `data` zawiera `state.db`, duże załączniki, instalacje agentów, katalogi robocze i projekty tymczasowe. `state` przechowuje rotowane logi i informacje diagnostyczne. `cache` można usunąć bez utraty treści. Ścieżki systemowe powstają przez API systemu, z obsługą przekierowanych folderów i brakujących zmiennych.

#### Minimalny model danych

| Tabele | Reguła |
|---|---|
| `projects, repos, workspaces, workspace_roots` | Tożsamość w bazie jest niezależna od wyświetlanej nazwy. Zmiana lokalizacji wymaga ponownej weryfikacji zakresu. |
| `threads, sessions, runs, runtime_requests` | Lokalny wątek może mieć wiele historycznych sesji. Tylko jedna tura jest aktywna. Prośba wygasa razem z sesją. |
| `turn_items, messages, queued_messages, drafts` | Unikalne `(thread_id, seq)`, stałe `item_id` do aktualizacji, kolejka uporządkowana w obrębie wątku. Indeks po `(thread_id, seq)` obsługuje stronicowanie. |
| `command_receipts, effects, changes` | Klucz komendy, skrót treści, wynik, status zadania, numer próby i wersja danych. Retencja dziennika jest niezależna od historii rozmów. |
| `blobs, blob_refs, checkpoints, ui_state` | Plik zatwierdzamy przed utworzeniem referencji. Zbieranie nieużywanych danych uwzględnia otwarte operacje i okres ochronny. |

[SQLite w trybie WAL](https://www.sqlite.org/wal.html) z kluczami obcymi na każdym połączeniu, ograniczonym czasem oczekiwania na blokady i krótkimi odczytami. Jedna instancja zapisująca na katalog danych. Przed migracją wykonujemy spójną kopię przez API SQLite, sprawdzamy wersję i testujemy powrót z kopii. Nowszy nieobsługiwany schemat blokuje zapis. Przy braku miejsca zachowujemy niezapisany tekst w widoku i proponujemy zapis ratunkowy.

#### Wspólna ścieżka edycji

1. `DocumentService` identyfikuje dokument przez katalog roboczy i zweryfikowaną ścieżkę. Odczyt zapamiętuje wersję dysku, kodowanie, BOM i EOL. Obsługę zaczynamy od UTF-8 z ochroną danych binarnych i nieobsługiwanych kodowań. Plików mieszanych nie normalizujemy bez decyzji.
2. [Żądania plikowe ACP](https://agentclientprotocol.com/protocol/v1/file-system) przechodzą przez ten sam model co edycja. Sprawdzamy zakres, ścieżki absolutne, dowiązania, punkty ponownej analizy i możliwość zmiany celu w trakcie operacji. Poza zakresem zwracamy błąd. Odczyt otwartego bufora respektuje zgodę na udostępnienie niezapisanej treści.
3. Zapis przy nieaktualnej wersji dysku lub kolizji z niezapisanym buforem trafia do porównania. Dane zapisujemy w tle do pliku obok celu, z zachowaniem wymaganych uprawnień i bezpieczną podmianą właściwą dla systemu. Błąd pozostawia bufor zmieniony. Wynik zapisu rewizji N nie czyści zmian N+1.
4. Obserwator plików wykrywa zewnętrzne edycje, również z poleceń agenta. Zdarzenie jest wskazówką do odczytu. Po utracie zdarzeń wykonujemy ponowny skan. Na niedziałających systemach powiadomień stosujemy okresowe odświeżanie ograniczone do aktywnych katalogów.

#### Git i punkty przywracania od M2

- Git CLI otrzymuje tablicę argumentów, a operacje na ścieżkach korzystają z literalnych ścieżek i separatorów NUL, np. `git status --porcelain=v2 -z`. Odczytujemy właściwy katalog Git i katalog wspólny dla worktree. Normalizacja CRLF/LF dotyczy porównania tekstu. Unikamy zamiany wszystkich znaków `\` na `/`, bo na Unix ukośnik odwrotny może być częścią nazwy.
- Punkt przywracania budujemy pod blokadą katalogu roboczego z unikalnym tymczasowym indeksem, na podstawie [`git read-tree`](https://git-scm.com/docs/git-read-tree) dla HEAD lub `--empty` przy braku pierwszego commita. Dodajemy tylko zatwierdzone ścieżki, uwzględniamy usunięcia. Sprawdzamy filtry, limity, pliki nieśledzone i wyłączenia. Nie zastępujemy indeksu użytkownika.
- `write-tree` i `commit-tree` tworzą obiekt, a [`update-ref`](https://git-scm.com/docs/git-update-ref) z kontrolą poprzedniej wartości publikuje lokalną referencję. Zapamiętujemy identyfikator w SQLite. Operacje Git i bazy mogą zakończyć się osobno, dlatego przy starcie uzgadniamy brakujące wpisy. Referencje nie zapewniają poufności danych.
- Przywrócenie wymaga podglądu zakresu i zabezpieczenia aktualnego stanu. Przy zmianach w indeksie, brudnym buforze lub konflikcie przerywamy do wyjaśnienia. Przed wspólnym cofnięciem wątku i plików sprawdzamy zdolność agenta do cofnięcia rozmowy. Jeśli jej brak, proponujemy osobny wątek z kopią kontekstu. Nie wykonujemy automatycznego `reset --hard` ani `clean`.

### 6.9 Płynność i ograniczenia zasobów

- Na wątku GPUI pozostają obsługa okna i krótkie aktualizacje widoków. Odczyty, skanowanie, kompresja, parsowanie, liczenie różnic i zapis trafiają do zadań w tle z limitami współbieżności.
- Punkt wyjścia do pomiarów to 200 elementów na stronę historii oraz scalanie fragmentów tekstu co około 16 ms. Finalizacja, odmowa i błąd nie czekają na kolejną porcję. Nowa rewizja unieważnia wyłącznie powiązane wyniki.
- Bufory terminala i strumienia wyjściowego mają limit bajtów. Przy utracie fragmentu pokazujemy oznaczenie przerwy. Nie usuwamy po cichu zgód, końców tur ani tekstu zapisanego przez użytkownika. Kolejka pełna oznacza kontrolowane wstrzymanie odczytu danych lub ponowną synchronizację.
- Mierzymy p50 i p95 czasu otwarcia, opóźnienie wpisywania, klatki przekraczające budżet odświeżania, zużycie pamięci i liczbę procesów. Próby na tej samej maszynie w trybie release z zimnym i ciepłym startem. Osobno milion syntetycznych wierszy i duży rzeczywisty wątek z SQLite. Cele ustalamy po pierwszym pomiarze bazowym.

### 6.10 Błędy, diagnostyka i prywatność

Biblioteki zwracają typowane błędy z przyczyną. Widok wyświetla działanie naprawcze, np. porównanie plików po konflikcie albo ponowne logowanie. Nigdy nie pokazujemy sukcesu przed potwierdzeniem zapisu lub odpowiedzią zewnętrznej usługi.

Logujemy identyfikatory operacji, czasy i klasy błędów. Pomijamy surowy protokół, treść wiadomości, środowisko procesu, nagłówki i sekrety. Diagnostyka na żądanie podlega filtrowaniu przed zapisem i podglądowi przed eksportem. Historia rozmów i załączniki zawierają dane użytkownika. Mają osobne zasady usuwania, a wyczyszczenie pamięci podręcznej nie usuwa rozmów.

### 6.11 Rozbudowa bez zmiany całej aplikacji

| Chcę dodać | Gdzie wprowadzam zmianę | Dowód poprawności |
|---|---|---|
| Czwartego agenta ACP | Manifest, profil i ewentualne mapowanie w `bc-agent/acp` | Te same testy otwarcia, odpowiedzi, Stop i utraty procesu. Brak warunku po nazwie w GPUI. |
| Inny protokół | Implementacja `AgentDriver` i rejestracja w `bc-app` | Symulowany transport i testy kontraktu wspólnego z ACP. |
| Narzędzie MCP, np. odczyt diffu | Istniejąca operacja silnika, schemat i zakres w rejestrze, opcjonalny renderer | Test odmowy dla innego projektu, limitu wyniku i ogólnego widoku bez renderera. |
| Nowy panel | Fabryka, klucz układu, akcje i subskrypcje w module `bc-ui` | Otwarcie w dwóch oknach, zamknięcie zwalniające subskrypcję i odtworzenie układu. |
| Nową regułę, np. odłożenie wątku | Decyzja w `bc-core`, komenda silnika i migracja, jeśli zmienia dane | Test stanu przed i po, duplikatu oraz restartu w trakcie operacji. |
| Integrację z systemem | Wąski port i implementacja w `bc-platform`, natywne kontrolki w `bc-ui` | Test braku uprawnień, dostępności i działania zastępczego na trzech systemach. |

Przy zmianie formatu danych najpierw dodajemy zgodny odczyt i migrację przykładu z poprzedniej wersji. Przy zmianie kontraktu agenta aktualizujemy transkrypty. Proponowane decyzje o nowym procesie, protokole lub trwałym formacie zapisujemy w repozytorium z przyczyną i sposobem wycofania.

<a id="motywy"></a>

### 6.12 Motywy i personalizacja

**Dzień 0.** Użytkownik wybiera jasny, ciemny lub systemowy wygląd, wskazuje osobne palety jasną i ciemną, przegląda je strzałkami, akceptuje Enterem lub cofa podgląd klawiszem Esc. Opcja „Otwórz folder motywów” działa na każdym systemie. Do zmiany jednego koloru wystarczy wpis w `settings.json`.

```json
{
  "theme_overrides": {
    "primary.background": "#7051D5",
    "app.git.modified": "#E8A64A"
  }
}
```

**Przykładowy plik `config/themes/śliwka.json`** w proponowanym formacie aplikacji, z własnym numerem wersji. Adapter tłumaczy go na `ThemeSet` biblioteki. Nie oczekujemy automatycznej obsługi pól `extends` i `app.*` przez GPUI Kit.

```json
{
  "version": 1,
  "id": "sliwka",
  "name": "Śliwka",
  "extends": "builtin.dark",
  "tokens": {
    "background": "#18151F",
    "foreground": "#F0EBF6",
    "primary.background": "#825ED6",
    "app.chat.user.background": "#2C233C",
    "app.git.added": "#71D4A1",
    "app.diff.removed.background": "#462735"
  },
  "typography": {
    "font.size": 15,
    "mono_font.size": 14
  }
}
```

1. `bc-theme` sprawdza wersję, typy, zakresy, identyfikatory i dozwolone tokeny. Bazy wskazujemy po ID, bez pobierania plików z URL. Odrzucamy cykle, brakującą bazę i powtórzone ID. Wbudowane palety muszą pokrywać wszystkie wymagane tokeny.
2. Nakładamy bazę, dziedziczone warianty i jawne nadpisania użytkownika. Generator z M2 tworzy edytowalną paletę wejściową. Przejściowy podgląd pozostaje w pamięci. Składnia, Git, diff, statusy narzędzi, zgody, sidebar i terminal mają osobne role, również dla zaznaczenia i fokusu.
3. Obserwator katalogu rozpoznaje zapis przez podmianę pliku. Po poprawnej walidacji publikujemy całą paletę z numerem rewizji. Błędne pole daje komunikat z lokalizacją. Poprzednia paleta nadal działa. Po usunięciu aktywnego motywu proponujemy odpowiednią bazę.
4. `bc-ui/theme` tworzy konfigurację GPUI Kit. W 0.13.0 klucze JSON to między innymi `font.family`, `mono_font.family`, `font.size`, `radius.lg`, `primary.background` i `accent.background`. Test sprawdza końcowy kolor kontrolki, nie tylko poprawność JSON. Wybrane tokeny udostępniamy również zatwierdzonym podglądom HTML.
5. Paleta kontrolek GPUI Kit jest globalna. Późniejsze akcenty projektu przekazujemy przez stan okna. Przełączanie projektu w jednym oknie nie może zmieniać drugiego. Test obejmuje również brak wybranej czcionki, skalowanie, kontrast i rozróżnianie statusów przez ikonę lub tekst.
6. W M2 dochodzą czcionki, gęstość, generator palety, edytor z próbnikiem koloru, eksport oraz reset pola. Import pliku motywu VS Code (SET-09) ma priorytet P1 od 15 grudnia 2026 r. Pełne warianty projektowe pozostają dalszym rozszerzeniem.

<a id="platformy"></a>

### 6.13 Windows, macOS i Linux od pierwszego wydania

Kolejność od 15 grudnia 2026 r.: macOS, potem Windows. Linux jest odłożony bezterminowo, a jego opisy i kryteria poniżej nie blokują etapów.

**Proponowana minimalna macierz odbioru** obejmuje Windows 11 x86_64 MSVC, macOS na Apple Silicon i Linux x86_64 z glibc (Ubuntu 24.04 jako punkt odniesienia). Na Linuksie sprawdzamy osobno X11 oraz natywny Wayland. To pierwszy zestaw testowy. Dokładne minimalne wersje systemów, macOS Intel, Windows ARM64 i Linux ARM64 wymagają własnego wyniku budowy, uruchomienia oraz dostępności agentów przed deklaracją wsparcia.

| Obszar | Windows | macOS | Linux |
|---|---|---|---|
| Budowanie aplikacji | Rust MSVC, Build Tools z C++ i Windows SDK | Rust, Xcode i odpowiedni SDK oraz narzędzia Metal | Rust, linker, pkg-config, zależności GPUI dla X11 i Wayland, działający stos graficzny |
| Widok HTML jako opcja | WebView2, próba zasłaniania menu, fokus i skalowanie | WKWebView, skróty, fokus, Retina | WebKitGTK na X11/XWayland, widok źródła na natywnym Waylandzie i bez bibliotek |
| Procesy i interaktywny terminal | [Job Object](https://learn.microsoft.com/en-us/windows/win32/procthread/job-objects), ConPTY | Grupa procesów, PTY, środowisko aplikacji uruchomionej przez Finder | Grupa procesów, PTY, w razie dostępności usługa nadzorująca sesję |
| Przechowywanie sekretów | Credential Manager | Keychain | Secret Service, przy braku usługi wyłącznie pamięć sesji |
| Skróty i dane wejściowe | Ctrl, AltGr, IME, skala per monitor | Cmd, Option, menu systemowe, zamknięcie okna i zakończenie aplikacji | Ctrl, AltGr, IME, schowek, przeciąganie i okna dialogowe na obu backendach |
| Instancja i IPC | Blokada danych i named pipe z kontrolą użytkownika | Blokada danych i prywatne gniazdo Unix | Blokada danych i gniazdo w prywatnym katalogu czasu wykonania |
| Pierwsza dystrybucja z aktualizacjami | Podpisany instalator użytkownika | Podpisana i notaryzowana aplikacja `.app` z instalatora `.pkg` | AppImage w katalogu użytkownika, test bez opcjonalnego WebKitGTK |

**Reguły implementacji.**

- `cfg(target_os)` i zależności Cargo właściwe dla platformy są przy konkretnym adapterze. Kod domenowy nie wybiera powłoki ani separatora ścieżek. Brak możliwości systemowej zwraca jawny stan niedostępności.
- Wykrywanie procesu testujemy z ikony, bez uruchomionej powłoki użytkownika. Unikamy niejawnego uruchamiania skryptów profilu i wyszukiwania programów w aktualnie otwartym repozytorium. Wersje npm uruchamiamy bezpośrednio przez zweryfikowany Node i punkt wejścia, gdy dany pakiet na to pozwala. Uwzględniamy [odmienne zasady argumentów skryptów Windows](https://doc.rust-lang.org/std/process/struct.Command.html#method.arg).
- Na Windows przypisujemy proces do Job Object przed uruchomieniem potomków i sprawdzamy błąd przypisania. Na Unix tworzymy osobną grupę, prosimy o zakończenie, czekamy ograniczony czas, zatrzymujemy pozostałe procesy i odbieramy status dziecka. Grupa nie gwarantuje sprzątania po awarii rodzica. Po awarii aplikacji odrębny nadzorca ma wykryć zamknięcie kanału rodzica i posprzątać grupę. Ten przypadek wymaga osobnego testu. Nie zabijamy procesu wyłącznie na podstawie starego PID.
- Pliki i argumenty pozostają w `PathBuf` i `OsString` do granicy konkretnego protokołu. Lokalna reprezentacja ścieżki w bazie powinna być odwracalna (bajty na Unix, jednostki UTF-16 na Windows, oznaczenie formatu). Jeśli protokół nie przeniesie nazwy bezstratnie, wyjaśniamy ograniczenie. Testujemy Unicode, spacje, wielkość liter, długie ścieżki, symlinki, junctions, CRLF i LF.
- Pakiet podstawowy i wariant z WebView budujemy oddzielnie. Umieszczenie zależności w `Option` w kodzie nie usuwa dynamicznego linkowania. Jeżeli jeden pakiet Linux ma startować przy braku WebKitGTK, wersja bazowa musi być od niego niezależna również w pliku wykonywalnym.

<a id="aktualizacje"></a>

### 6.14 Automatyczne aktualizacje z GitHub Releases (DSK-03)

**Oczekiwane zachowanie.** Po jednorazowej instalacji użytkownik otrzymuje następne stabilne wersje bez ręcznego pobierania i rozpakowywania plików. Przykładowo podczas pracy na 0.1.0 pojawia się wydanie 0.1.1. Aplikacja pobiera je w tle i wyświetla „Wersja 0.1.1 gotowa” z opcjami **Co nowego**, **Uruchom ponownie teraz** i **Przy wyjściu**. Jeśli użytkownik nic nie wybierze, instalacja nastąpi po następnym bezpiecznym zakończeniu programu. Nie otwieramy ponownie aplikacji, którą użytkownik zamknął.

W [T3 Code](https://github.com/pingdotgg/t3code/blob/7b8f7bb9a39d253039b16cc0f9410ccc8bddf302/apps/desktop/src/updates/DesktopUpdates.ts#L1186-L1205) sprawdzanie działa po uruchomieniu, cyklicznie i po wybudzeniu. [Panel boczny T3](https://github.com/pingdotgg/t3code/blob/7b8f7bb9a39d253039b16cc0f9410ccc8bddf302/apps/web/src/components/sidebar/SidebarUpdatePill.tsx#L322-L352) rozróżnia pobieranie i instalację. W Better Code domyślnie automatyzujemy oba kroki. Aktualizowanie agentów ACP ma osobne ustawienia i przebieg (AGT-22).

#### Zachowanie klienta

1. Po pierwszym wyświetleniu okna odczekaj około 15 sekund. Sprawdzaj co godzinę i po wybudzeniu, jeśli minął termin. Łącz równoczesne żądania ze wszystkich okien. Awaria sieci nie blokuje startu. Po błędzie zwiększaj odstęp między próbami, uwzględniając ograniczenia GitHuba.
2. Sprawdź [ostatnie stabilne wydanie](https://docs.github.com/en/rest/releases/releases#get-the-latest-release) przez `GET /repos/whoyoux/better-code-rust/releases/latest`. Publiczny klient działa bez tokenu. Pomijaj szkice, wersje testowe i wersje nieprzewyższające zainstalowanej według [SemVer](https://semver.org/). Dobieraj plik do systemu, architektury, ABI i rodzaju instalacji. Brak odpowiedniej paczki pozostawia obecną wersję.
3. Pobierz i sprawdź podpisany manifest. Wyświetl wersję docelową, rozmiar i postęp. Pobieraj do prywatnego pliku tymczasowego z limitem rozmiaru. Niepełny plik nie może przejść do instalacji. Po wznowieniu lub restarcie sprawdź go ponownie. Zweryfikowany pakiet oznacz jako gotowy do instalacji.
4. Przy wyjściu albo po wybraniu restartu sprawdź wszystkie okna i sesje. Wstrzymaj przyjmowanie nowych zadań. Aktywny agent, oczekująca zgoda, zapis pliku lub operacja Git odraczają automatyczną instalację. Pokaż przeszkodę, pozwól poczekać albo anulować restart. Nie kończ tury za użytkownika. Przy niezapisanych plikach obowiązuje zwykły dialog zapisu. Anulowanie wyjścia przywraca działanie kolejki.
5. Zapisz szkice i układ okien, zamknij sesje, opróżnij kolejkę zapisu i zamknij bazę. Przekaż gotowy pakiet instalatorowi, który poczeka na zakończenie procesu i podmieni program. Na macOS samo zamknięcie okna nie oznacza zakończenia procesu. Awaria, uśpienie i wymuszone ubicie procesu nie są zgodą na instalację.

W **Ustawieniach → Aktualizacje** pokazujemy bieżącą wersję, ostatnie sprawdzenie, opis zmian, przycisk „Sprawdź teraz” oraz tryby „Automatycznie”, „Tylko powiadamiaj” i „Ręcznie”. W M1 obsługujemy kanał stabilny. Kanał beta można dodać później jako świadomy wybór użytkownika. Projekt, agent i narzędzia MCP nie mogą zmienić źródła, kluczy ani polityki instalacji.

#### Podział odpowiedzialności

| Moduł | Zadanie |
|---|---|
| `bc-engine/updates` | Jeden koordynator na proces. Zarządza harmonogramem i stanami `Idle → Checking → Downloading → Verifying → Ready → Applying`. W trybie powiadomień czeka w `Available`. Przechowuje powód odroczenia i umożliwia ponowienie po błędzie. |
| `bc-platform/updates` | Implementuje porty `UpdateSource` i `UpdateInstaller`. Pobiera wydania, sprawdza pakiety i współpracuje z instalatorem systemowym. Wersja deweloperska z Cargo nie nadpisuje plików z kompilacji. Instalację zarządzaną przez menedżer pakietów aktualizuje jej właściciel. |
| `bc-ui` | Jeden stan widoczny w pasku bocznym i ustawieniach. Opis zmian wyświetlany bez wykonywania kodu z treści wydania. |
| `bc-app` i `bc-store` | Inicjalizacja instalatora, koordynacja zamknięcia okien, bezpieczna migracja danych i potwierdzenie prawidłowego startu. |

Używamy [Velopack dla Rust](https://docs.velopack.io/getting-started/rust) 1.2.161. `VelopackApp` obsługuje wywołania instalatora przed GPUI. [FileSource](https://docs.rs/velopack/latest/velopack/sources/struct.FileSource.html) dostaje zweryfikowane lokalne pliki. Po zamknięciu SQLite aplikacja przekazuje pełną paczkę do [instalacji po wyjściu](https://docs.rs/velopack/latest/velopack/struct.UpdateManager.html#method.wait_exit_then_apply_updates). Windows używa bezpośrednio `Update.exe apply --wait` z powodu problemu z oczekiwaniem na PID. Wyniki opisują [próby Windows](testy/m0d-windows.md) oraz [macOS i Linuksa](testy/dsk-03g.md).

#### Od tagu do instalacji

- [Workflow release.yml](../.github/workflows/release.yml) i [xtask](../xtask/src/main.rs) tworzą archiwa i sumy SHA-256, instalator Windows, aplikację macOS z UpdateMac, AppImage z UpdateNix i osobny zestaw `*-full.nupkg` oraz `releases.<platforma>.json` dla każdego systemu. Wydane v0.3.0 obsługuje automatyczną podmianę tylko na Windows po instalacji przez Setup.exe.
- Zatwierdzony tag `vX.Y.Z` musi odpowiadać wersji `bc-app`. Wydanie stabilne wymaga podpisanego manifestu, a tag z przyrostkiem oznacza wersję testową bez manifestu. Zwykłe kompilacje i PR-y nie mają dostępu do kluczy ani do publikacji.
- **Podpisy** obejmują końcowe pliki po podpisaniu i notaryzacji na macOS. Windows i Linux pozostają bez podpisu wydawcy. Dla wszystkich systemów tworzymy `update-v1.json` z identyfikatorem produktu, wersją schematu, wersją aplikacji, kanałem, tagiem, platformami, nazwami, rozmiarami i skrótami SHA-256 archiwów, indeksów i paczek aktualizacji. Podpisujemy dokładne bajty manifestu kluczem Ed25519. Klucz publiczny trafia do aplikacji. Przed zmianą klucza wydajemy wersję przejściową ufającą obu kluczom.
- **Publikacja** następuje dopiero po dołączeniu kompletu paczek, manifestu, podpisu i opisu zmian do [szkicu GitHub Release](https://docs.github.com/en/repositories/releasing-projects-on-github/managing-releases-in-a-repository). Wydanie stabilne oznaczamy jako najnowsze po sprawdzeniu kompletności. Zalecane są niezmienne wydania. Poprawkę dostarczamy pod wyższym numerem.
- **Weryfikacja** wiąże manifest, podpis, indeks i paczkę z tym samym wydaniem. Klient odrzuca błędny podpis, niezgodność produktu, wersji lub kanału, obce ścieżki, starszą wersję i niezgodne skróty. Suma pobrana obok pliku bez uwierzytelnionego manifestu nie wystarcza. Przed przekazaniem do instalatora sprawdzamy ponownie pliki i uprawnienia katalogu.

#### Odzyskiwanie po błędzie

Przed podmianą zachowujemy ostatnią działającą wersję, identyfikator próby i zgodną kopię danych potrzebnych do migracji, w tym [spójną kopię SQLite](https://www.sqlite.org/backup.html). Informacja o aktualizacji i dane użytkownika znajdują się poza katalogiem instalacji. Brak miejsca lub błąd kopii zatrzymuje podmianę.

Pierwszy start nowej wersji sprawdza migracje, bazę i inicjalizację okna przed przyjęciem nowych zapisów i uruchomieniem agentów. Brak sieci lub logowania do agenta nie oznacza awarii programu. Przy instalacji bez restartu kontrola następuje dopiero przy następnym uruchomieniu.

Osobny mechanizm odzyskiwania ma wykryć nieudany start nawet wtedy, gdy GPUI nie otworzy okna. Po potwierdzonej awarii wraca do ostatniej działającej wersji i zgodnego stanu danych, blokuje ponowną instalację wadliwego wydania oraz wyjaśnia problem. Nie przywraca automatycznie starej bazy, jeżeli powstały już nowsze dane użytkownika. W takiej sytuacji zachowuje oba stany i włącza tryb naprawy. Ten mechanizm wymaga własnego testu poza standardową instalacją Velopack.

### 6.15 Ustawienia dostawców i zgodność z regulaminami (PRV)

**Cel.** W **Ustawieniach → Dostawcy** użytkownik włącza Claude, Codex i Kilo Code. Dla każdego widzi, czy adapter jest zainstalowany, czy przy Codex działa Node.js i czy jest zalogowany. Może zainstalować adapter, zalogować się i sprawdzić stan ponownie. Wzorem jest T3 Code (`apps/web/src/components/settings/ProviderSettingsPanel.tsx`, `ProviderInstanceCard.tsx`, `providerStatus.ts`; po stronie serwera `ClaudeAuth.ts`, `CodexCliAuth.ts`, `AcpRegistrySupport.ts`). Przegląd kodu T3 (`109a18ef`) i regulaminów: 13 grudnia 2026 r.

**Zasady zgodności. Obowiązują każdą zmianę w tym obszarze.**

1. **Nigdy nie dotykamy danych logowania dostawcy.** Nie czytamy, nie kopiujemy, nie przechowujemy i nie pośredniczymy w tokenach ani plikach `~/.claude/.credentials.json`, wpisach pęku kluczy Claude, `~/.codex/auth.json` ani `auth.json` Kilo. Nie wywołujemy prywatnych endpointów dostawców tokenem użytkownika i nie podszywamy się pod ich CLI (`user-agent`). T3 ma tu wyjątek, `claudeResetCredits.ts` (odczyt tokenu OAuth i wywołania `api.anthropic.com/api/oauth/*`), którego **nie kopiujemy**. Źródła: [Claude Code – legal and compliance](https://code.claude.com/docs/en/legal-and-compliance) („developers may not collect, store, or intermediate Claude.ai credentials or session tokens”), [Codex auth](https://learn.chatgpt.com/docs/auth) („Treat `~/.codex/auth.json` like a password”).
2. **Logowanie wykonuje oficjalne narzędzie dostawcy, przez jego własny przepływ.** Metody bierzemy z `initialize.authMethods` adaptera ACP.
   - Metoda `terminal` (Claude: `--cli auth login --claudeai` / `--console`; Kilo: `kilo auth login`): uruchamiamy ją w widocznym terminalu systemowym. Przed startem pokazujemy dokładne polecenie, argumenty i zmienne. Zgodnie z [ACP authentication](https://agentclientprotocol.com/protocol/v1/authentication) nie wysyłamy dla niej `authenticate`.
   - Metoda `agent` (Codex: `chat-gpt`, `chat-gpt-device-code`): wysyłamy `authenticate`, a przeglądarkę otwiera i tokeny zapisuje sam Codex.
   - Nie osadzamy stron logowania claude.ai ani OpenAI we własnym widoku i nie odbieramy callbacków OAuth.
   - Nie używamy `claude setup-token` ani `CLAUDE_CODE_OAUTH_TOKEN`.
   - Wylogowanie tylko przez CLI albo metodę `logout`, jeśli adapter ją ogłasza.
3. **Stan logowania sprawdzamy pasywnie.** Najpierw obecność adaptera i jego wersja (z zapisu instalacji `better-code.json` albo z `package.json`), a dla adapterów npm także Node.js. Potem ACP `initialize` (i `session/new` tylko na wyraźne „Sprawdź”) albo polecenie statusu CLI (`--cli auth status`, `codex login status`, `kilo auth list`). Kontrola w tle nie może otwierać logowania, uruchamiać hooków ani serwerów MCP. Pól `name`, `email` i `organization` nie zapisujemy w logach ani nigdzie nie wysyłamy. Pokazujemy stan („Zalogowano”), nie dane konta.
4. **Własny sekret to tylko wklejony przez użytkownika klucz API** (`ANTHROPIC_API_KEY`, `OPENAI_API_KEY`/`CODEX_API_KEY`, klucz Kilo). Trzymamy go w pęku kluczy systemu (Windows Credential Manager, Keychain, Secret Service), przekazujemy wyłącznie procesowi danego adaptera, nigdy nie wyświetlamy ponownie i nie logujemy. To etap PRV-07.
5. **Instalacja tylko po potwierdzeniu dokładnej listy.** Zanim cokolwiek się pobierze, użytkownik widzi, co chcemy zainstalować, kto to wydał, adres i nazwę każdego pliku, wersję, rozmiar, sumę SHA-256 i folder docelowy, a dla npm także dokładne polecenie. Pobieranie rusza dopiero po kliknięciu potwierdzenia. Claude i Kilo Code to oficjalne gotowe programy z wydań ich twórców, w przypiętych wersjach, z sumami zapisanymi w kodzie i sprawdzanymi przed rozpakowaniem; nie potrzebują Node.js. Codex instalujemy przez `npm ci` z przypiętego `scripts/agents/codex/package-lock.json`, który zawiera sumy wszystkich pakietów. Wszystko trafia do katalogu danych aplikacji. Nie modyfikujemy tych plików i nie dołączamy ich do naszych paczek. Node.js nie pobieramy ani nie instalujemy: gdy brakuje go dla Codexa, wyjaśniamy po co jest, otwieramy nodejs.org i sami wykrywamy instalację. Przed instalacją pokazujemy linki do licencji i regulaminu dostawcy (decyzja z 15 grudnia 2026 r., [stan prac](STAN-PRAC.md)).
6. **Tylko lokalnie i jedno konto użytkownika na instancję.** Bez przekaźnika, trybu hostowanego, współdzielenia kont ani automatycznego przełączania lub rotacji kont. T3 celowo tego nie robi: „to avoid risking provider TOS bans”. Kilka kont wolno obsłużyć tylko jako osobne instancje z udokumentowanym `CLAUDE_CONFIG_DIR` / `CODEX_HOME` (AGT-06).
7. **Nazwy i oznaczenia.** Dostawcę Anthropic pokazujemy jako **„Claude”**. Opis to „uruchamia Claude Code zainstalowany lokalnie”. Etykieta „Claude Code” jest niedozwolona dla produktów na Agent SDK. Bez „Claude”, „Codex” ani „GPT” w nazwie naszej aplikacji. W ustawieniach i README: „Better Code nie jest powiązany z Anthropic, OpenAI ani Kilo Code”. Identyfikatory profili zapisane w bazie (`Claude Code`, `Codex`, `Kilo Code`) się nie zmieniają, zmienia się tylko etykieta.
8. **Prywatność.** Prompty trafiają bezpośrednio do dostawcy na jego warunkach i mówimy to w ustawieniach. Własna telemetria tylko po włączeniu, bez promptów i kodu. Wyłączniki telemetrii dostawców są etapem PRV-08: Claude `DISABLE_TELEMETRY`, `DISABLE_ERROR_REPORTING`; Codex `analytics.enabled=false`; Kilo `KILO_TELEMETRY_LEVEL=off`.

**Decyzja właściciela projektu z 13 grudnia 2026 r.** Dla Claude zachowujemy sposób logowania stosowany w T3 Code. Aplikacja pokazuje metody ogłoszone przez adapter ACP i na żądanie użytkownika otwiera oficjalne CLI w terminalu. Better Code nie obsługuje formularza logowania ani tokenów subskrypcji. Ta decyzja dotyczy integracji technicznej. Nie oznacza uzyskania zgody Anthropic. Przy zmianach integracji należy ponownie sprawdzić [warunki Claude Code](https://code.claude.com/docs/en/legal-and-compliance) i [dokumentację Agent SDK](https://code.claude.com/docs/en/agent-sdk/overview).

| ID | Funkcja | Rozwiązanie | Moduł | Priorytet |
|---|---|---|---|---|
| PRV-01 | Ekran **Ustawienia → Dostawcy**: lista z przełącznikiem włączenia, wersją i stanem. Szczegóły po wybraniu dostawcy. | Stany jak w T3 `providerStatus.ts`: Sprawdzanie / Wyłączony / Nie zainstalowano / Brak Node.js / Niezalogowany / Wymaga uwagi / Gotowy · wersja. Przycisk „Sprawdź ponownie” z czasem ostatniej kontroli. | `bc-ui/settings` | P0 |
| PRV-02 | Włączanie i wyłączanie | Zapis w ustawieniach aplikacji. Wyłączony dostawca nie jest sprawdzany, znika z wyboru w composerze i nie przyjmuje nowych tur. Historia zostaje. | `bc-engine/settings` | P0 |
| PRV-03 | Wykrywanie instalacji | Adapter w katalogu danych i jego wersja: gotowy program z `better-code.json` albo pakiet npm z `package.json`. Node.js 22+ (także spoza PATH aplikacji) tylko dla pakietów npm. Wynik z czasem kontroli. | `bc-platform/providers` | P0 |
| PRV-04 | Instalacja i naprawa | Po potwierdzeniu dokładnej listy plików (zasada 5), z postępem, anulowaniem, wznowieniem i błędem. Claude i Kilo Code na macOS i Windows: archiwum wydania z przypiętą sumą. Codex, a na Linuksie wszyscy: `npm ci` z przypiętym lockfile. Cel to `agents/v2/<dostawca>`. Ten sam mechanizm obsługuje instalację z terminala. | `bc-platform/{native,providers}` | P0 |
| PRV-05 | Stan logowania | Pasywny status z adaptera lub CLI (zasada 3). „Niezalogowany” tylko przy jednoznacznym sygnale, w innym razie „Wymaga uwagi”. | `bc-agent/auth` | P0 |
| PRV-06 | Logowanie i wylogowanie | Metody `terminal` w terminalu systemowym, `agent` przez `authenticate` (zasada 2), potem ponowne sprawdzenie. | `bc-agent/auth` | P0 |
| PRV-07 | Klucze API | Pole „Klucz API” na dostawcę, pęk kluczy systemu, zmienna tylko dla procesu adaptera | `bc-platform/secrets` | P1 |
| PRV-08 | Prywatność i telemetria dostawców | Notatka o przepływie danych i przełączniki telemetrii dostawców (zasada 8) | `bc-ui/settings` | P1 |
| PRV-09 | Aktualizacje programów dostawców (Claude, Codex, Kilo Code) | Sprawdzanie w tle, informacja „Dostępna wersja X”, pobranie i instalacja dopiero po wyraźnej zgodzie, powrót do poprzedniej wersji (AGT-22). Opis pod tabelą. | `bc-platform/{native,providers}`, `bc-engine/providers`, `bc-ui/settings` | P1 |
| PRV-10 | Własna ścieżka CLI i katalog konfiguracji | `CLAUDE_CODE_EXECUTABLE`, `CODEX_PATH`, `CLAUDE_CONFIG_DIR`, `CODEX_HOME` na instancję (AGT-06) | `bc-engine/settings` | P2 |

#### Aktualizacje programów dostawców (PRV-09)

**Życzenie właściciela z 16 grudnia 2026 r.** Gdy wyjdzie nowa wersja Claude, Codex lub Kilo Code, Better Code ma o tym wiedzieć i powiedzieć użytkownikowi. Pobiera i instaluje ją dopiero po jego wyraźnej zgodzie.

**Punkt wyjścia.** Wersje, adresy i sumy są zapisane w kodzie ([`native.rs`](../crates/bc-platform/src/native.rs)) i w `scripts/agents/codex/package-lock.json`. Nową wersję użytkownik może więc dostać tylko z nowym wydaniem Better Code, a aplikacja nie porównuje wersji zainstalowanej z dostępną.

**Skąd wiemy o nowej wersji (zatwierdzone przez właściciela 16 grudnia 2026 r.).**

1. Zadanie w GitHub Actions raz dziennie porównuje przypięte wersje z najnowszymi stabilnymi wydaniami `agentclientprotocol/claude-agent-acp` i `Kilo-Org/kilocode` oraz z pakietem npm `@agentclientprotocol/codex-acp`. Gdy jest nowsza, zakłada zgłoszenie w repozytorium. Claude i Codex śledzimy przez adapter ACP, bo to jego instalujemy. Nowa wersja samego Claude Code lub Codexa trafia do użytkownika, gdy zawiera ją wydanie adaptera.
2. Po próbie zgodności zatwierdzamy wersję w podpisanym katalogu: dostawca, wersja, wydawca, adresy, rozmiary, sumy SHA-256 dla każdego systemu, a dla Codexa lockfile z sumami. Katalog publikujemy osobno, bez nowego wydania aplikacji.
3. Aplikacja pobiera katalog po starcie i potem raz dziennie, sprawdza podpis i porównuje wersje. To mały plik z danymi. Samo sprawdzenie nie pobiera programu, nie uruchamia go i nie wysyła danych użytkownika.

Aplikacja nie instaluje wprost „najnowszej” wersji od dostawcy, bo nie miałaby zaufanej sumy ani pewności, że ta wersja działa z Better Code.

**Co widzi użytkownik.**

- Znacznik przy Ustawieniach i przy dostawcy: „Dostępna wersja X”, obok wersja zainstalowana i odnośnik do opisu zmian.
- Przycisk „Aktualizuj” otwiera tę samą listę co instalacja (zasada 5). Pobieranie rusza dopiero po potwierdzeniu. Nie ma trybu automatycznego.
- „Pomiń tę wersję” ukrywa informację do następnej wersji. Ręczne „Sprawdź aktualizacje” działa zawsze, a sprawdzanie w tle można wyłączyć.
- Każdego dostawcę aktualizuje się osobno. Wyłączony lub niezainstalowany nie pokazuje informacji.

**Instalacja.** Nowa wersja trafia do osobnego katalogu i staje się aktywna dopiero po sprawdzeniu sumy i udanym ACP `initialize`. Trwająca tura kończy się na starej wersji. Poprzednia wersja zostaje na dysku z przyciskiem „Wróć do poprzedniej wersji”. Logowanie i ustawienia dostawcy pozostają bez zmian. Programu zainstalowanego przez użytkownika poza Better Code nie aktualizujemy.

### 6.16 Narzędzia projektu bez Pythona

**Wdrożone w `f393242`.** [Pakiet xtask](../xtask/src/main.rs) i [alias Cargo](../.cargo/config.toml) zastąpiły narzędzia wydaniowe i instalator napisane w Pythonie. Polecenia działają w repozytorium na Windows, macOS i Linuksie.

| Polecenie | Zakres |
|---|---|
| `cargo xtask test-release` | Testy pakowania i podpisywania, w tym uruchomienie programu po rozpakowaniu. |
| `cargo xtask release` | Testy i kompilacja w trybie release z blokadą wersji zależności, następnie ZIP lub tar.gz oraz SHA-256. |
| `cargo xtask release --notary-profile PROFIL` | Lokalny podpis Developer ID i notaryzacja na Macu. |
| `xtask sign-macos` | Krok CI z gotowym plikiem wykonywalnym. Sekrety Apple trafiają tylko do kroku podpisywania. Weryfikujemy rozpakowane archiwum. |
| `cargo xtask install-agents [claude] [codex] [kilo]` | Instalacja wskazanych adapterów lub wszystkich bez argumentów. Deleguje do [instalatora Rust](../crates/bc-app/examples/install_agents.rs) i tych samych funkcji `bc-platform` co ekran Dostawcy. |

Nadal potrzebne są natywne zależności GPUI, narzędzia Apple do podpisywania na macOS oraz Node.js 22+ z npm do instalacji i uruchamiania Codexa (na Linuksie wszystkich adapterów). [Instrukcja wydawania](../README.md#release-builds) opisuje tryby podpisu i testy.

## 7. Biblioteki i kryteria wyboru

| Obszar | Kandydaci | Warunek przed włączeniem |
|---|---|---|
| Okna i edytor | [gpui-kit](https://docs.rs/crate/gpui-kit/0.13.0) z `gpui-pre`, komponenty i `syntect` | Pierwszy test na wersjach z PoC. Jeden zgodny zestaw GPUI, inicjalizacja i tekst na wszystkich platformach. |
| ACP | `agent-client-protocol` | Jeden stabilny wariant protokołu w teście trzech profili. Funkcje eksperymentalne za oddzielną flagą. |
| Silnik | `tokio`, ograniczone kanały, `thiserror`, `tracing` | Zatrzymanie procesu, przeciążenie kolejki i wyjście z programu bez blokowania GPUI. |
| Dane | `rusqlite` z SQLite dołączonym do wydania, `serde`, `serde_json`, `schemars` | Test migracji i FTS5 z rzeczywiście zbudowaną biblioteką. |
| Pliki i Git | `notify`, `similar`, Git CLI | Test zmiany nazwy, utraconych zdarzeń, zewnętrznego zapisu i repozytorium bez HEAD. |
| System | `directories` lub natywne API, `keyring`, `windows`, `rustix`, `portable-pty` | Sprawdzone funkcje Cargo i brakujące usługi systemowe, PTY dopiero w M2. |
| Motywy | `serde`, `schemars`, `palette` oraz adapter do `gpui-component` | Testy dziedziczenia, kluczy serializacji, zmiany palety i błędów. |
| Aktualizacje aplikacji | `velopack` i `vpk`, `semver`, `minisign-verify`, `sha2` | Próba instalacji wersji N, aktualizacji do N+1 i powrotu po błędzie na każdym systemie (§6.14). |
| Rozszerzenia | `rmcp`, opcjonalne `gpui-webview` i `wry`, później `alacritty_terminal` | Izolacja zależności, zgodność protokołu i osobny test pakietu na czystym systemie. |

Kandydaci w tabeli nie są deklaracją instalacji. Współdzielone wersje umieszczamy w `workspace.dependencies`, wersje przechodnie utrwalamy w `Cargo.lock`. Przed dystrybucją sprawdzamy licencje oraz warunki każdego faktycznie wybranego pakietu i archiwum agenta. Implementację Zeda traktujemy jako materiał porównawczy.

<a id="poc"></a>

## 8. Migracja z better-code-rust-poc

| Plik w `src` prototypu | Co wykorzystać | Co zmienić przed migracją |
|---|---|---|
| `main.rs`, `assets.rs` | Inicjalizacja GPUI Kit, zasoby i ikony | `bc-app` składa usługi. `bc-ui` korzysta z motywu użytkownika. Obsługa zamykania uwzględnia ostatnie okno na macOS. |
| `chat.rs` | Układ, wirtualizacja, obsługa wklejania | Rozdzielić `Workspace`, `ThreadView`, `Composer` i załączniki. Wyeliminować projekt z globalnego `current_dir` i symulację odpowiedzi w widoku. |
| `data.rs` | Dane do testu miliona wiadomości | Przenieść do danych testowych i symulowanego sterownika. Do zwykłej pracy używać sesji przez ACP. |
| `project.rs` | Leniwa lista, status Git, reguły prezentacji | `bc-platform` odpowiada za I/O. Zachować ścieżki bez strat, obserwować właściwe katalogi oraz scalać odświeżenia. |
| `project_panel.rs` | Nawigacja klawiaturą i płaska lista | Zarejestrować panel, użyć akcji i niezależnych tokenów Git. |
| `editor_pane.rs` | Karty, podświetlanie składni, różnice | Zastąpić synchroniczne `std::fs::write` w `save`. W `close` dodać Zapisz / Odrzuć / Anuluj. Chronić nowszy tekst po zapisie i wykrywać zmianę na dysku. |
| `html_render.rs` | Pomiar wysokości i przekazywanie motywu | Odłączyć pulę WebView od startu czatu. Testy izolacji, nakładek, ponownego wejścia i braku silnika. |

Migracja przebiega po jednej funkcji z testem zachowania. Prototyp pozostaje niezależną aplikacją i punktem odniesienia do czasu potwierdzenia danej funkcji w nowym projekcie.

<a id="plan"></a>

## 9. Plan prac i definicja dnia 0

| Etap | Zakres | Warunek zakończenia |
|---|---|---|
| M0a · próba techniczna | Rdzeń cyklu tury, testy w CI, minimalne okno, uruchamianie agentów, ACP i obserwacja zakończenia procesów | Okno otwiera się na trzech systemach bez WebView. Każdy profil przechodzi inicjalizację, rzeczywistą turę i test Stop. Wyniki w macierzy §10. |
| M0b · pierwszy pełny przepływ | `bc-engine`, SQLite, projekt, wątek, powiązanie sesji, tekst, zgoda, przerwanie, zapis i ponowne otwarcie | Jedna ścieżka wysłania dla wszystkich profili. Awaria po wysłaniu nie powoduje powtórki. Odmowa i anulowanie działają podczas streamingu. |
| M0c · przeniesienie podstaw PoC | Pliki, edytor, status Git, stronicowanie, ustawienia, motywy JSON i odświeżanie | Ten sam plik z edytora i ACP wykrywa konflikt. Zły motyw nie psuje okna. Dwa projekty nie mieszają danych. |
| M0d · próba aktualizacji | Dwie wersje minimalnego `bc-app`, testowe klucze i odseparowane wydania próbne. Sprawdzić pakowanie i instalację z §6.14, zanim wybierzemy instalator na stałe. | Na Windows, macOS i Linuksie wersja N pobiera N+1, aktualizuje się po wyjściu i potrafi wrócić po nieudanym starcie. |
| **M1 · pierwsze wydanie użytkowe** | Wszystkie P0, w tym instalacja i logowanie, opcje sesji, kolejka, załączniki, zgody, selektor motywu, aktualizacje z GitHub Releases oraz diagnostyka | Pełny odbiór z §10. Pierwsza publiczna instalacja zawiera mechanizm aktualizacji i klucz weryfikacyjny. Brak wyniku na jednym systemie albo dla jednego agenta blokuje deklarację dnia 0. |
| M2 · praca z kodem i personalizacja | Worktree, punkty przywracania, diff tury, terminal interaktywny, commit i push, generator palety i edytor motywów | Pełna ścieżka od promptu do przejrzenia i zatwierdzenia zmian. Zapisany motyw można przenieść między systemami. |
| M3 · integracje agentów | Dodatkowe profile, konta, przenoszenie kontekstu, pełny widok zużycia (USG-01…04). Wskaźniki w rozmowie (USG-05) wchodzą wcześniej, zaraz po M1-owych aktualizacjach. | Czwarty agent ACP dodany bez zmian w widoku rozmowy. Przeniesienie historii wymaga podglądu zakresu. |
| M4 · narzędzia | Konfiguracja serwerów, własne MCP, `html_render`, delegowanie i bezpieczne prośby o wartości | Narzędzie przechodzi testy uprawnień, limitów, nieznanego wyniku i cofnięcia dostępu po zamknięciu sesji. |
| M5–M6 · dalsze funkcje | Wyszukiwanie, organizacja wątków, kolejne okna, PR i CI, opcjonalne automatyzacje, głos | Osobne kryteria odbioru dla wybranych funkcji. |

**Przypisanie 50 pozycji P0 do prób odbioru.** Zakresy uwzględniają oba końce. Pozycje warunkowe sprawdzamy w dwóch wariantach, z funkcją i bez niej.

| Scenariusz | ID |
|---|---|
| Uruchomienie i sesja | AGT-01–05, AGT-07–12, AGT-14, AGT-22, AGT-26, AGT-29–31, DSK-05, DSK-10 |
| Projekt i dokument | THR-01, GIT-01, GIT-11, PNL-01, PNL-05 |
| Wysłanie i odbiór | CMP-01, CMP-04, CMP-06–07, TML-01–04, TML-06–10, TML-12 |
| Wygląd i konfiguracja | SET-01–03, SET-08, SET-14–17, SET-19 |
| Awaria i diagnostyka | DIA-01, DIA-04 |
| Aktualizacja i powrót do poprzedniej wersji | DSK-03 |

<a id="testy"></a>

## 10. Weryfikacja wydania

**Niezaznaczone pola oznaczają brak potwierdzenia.** To lista przyszłych prób nowej aplikacji. Budowanie biblioteki i odtwarzanie nagrań ACP nie zastępują rzeczywistej sesji agenta na danej platformie.

| Środowisko | Claude Code ACP | Codex ACP | Kilo Code ACP | Pliki i Git | Motywy i okna | Aktualizacja i powrót |
|---|---|---|---|---|---|---|
| Windows 11 x86_64 | ☐ | ☐ | ☐ | ☐ | ☐ | ☐ |
| macOS arm64 | ☐ | ☐ | ☐ | ☐ | ☐ | ☐ |
| Linux x86_64 X11 | ☐ | ☐ | ☐ | ☐ | ☐ | ☐ |
| Linux x86_64 Wayland bez XWayland | ☐ | ☐ | ☐ | ☐ | ☐ | ☐ |

**Próba M0a, Windows 11 x86_64, 12 grudnia 2026 r.** (`cargo run -p bc-app --example acp_probe -- all --live`, katalogi tymczasowe, bez narzędzi). To nie jest pełny odbiór z macierzy powyżej, tylko potwierdzenie ścieżki ACP:

| Profil | initialize + session/new | Tura z odpowiedzią (`end_turn`) | Stop (`cancelled`) |
|---|---|---|---|
| Claude Code (`claude-agent-acp` 0.117.1) | ✅ | ✅ | ✅ |
| Codex (`codex-acp` 2.14.1) | ✅ | ✅ we wcześniejszej próbie; ponownie zablokowane limitem konta ChatGPT do 22:28 | ✅ we wcześniejszej próbie |
| Kilo Code (7.8.32, `kilo/kilo-auto/free`) | ✅ | ✅ po obejściach z §ACP, także tura z narzędziem `glob` | ✅ |

Zgoda na narzędzie (`acp_probe -- "<profil>" --permission`, odczyt pliku spoza katalogu sesji, wybór pierwszej opcji typu `allow`): Claude Code ✅ (opcje „Yes”/„No”), Kilo Code ✅ (`external_directory`, opcje „Allow once”/„Always allow”/„Reject”), Codex do powtórzenia po odblokowaniu limitu. Uwaga: `claude-agent-acp` bez `permissions.defaultMode` startuje w trybie `auto`, a Kilo domyślnie zezwala na edycje w katalogu projektu, więc zwykły zapis pliku w katalogu sesji nie wywołuje prośby. Stop w trakcie oczekiwania, odrzucenie, prośba spoza tury i brak alarmu bezczynności podczas oczekiwania na użytkownika są sprawdzane testami bez kont.

Okno GPUI (rozmowy, odpowiedź markdown, karty zgód, composer z wyborem agenta) renderuje się na Windows przez `--features bc-ui/visual-test`. macOS i Linux: na razie tylko kompilacja krzyżowa `bc-core`, `bc-engine`, `bc-agent`, `bc-platform` z testami.

**M0b, etap 1: trwały stan (12 grudnia 2026 r.).** [`bc-store`](../crates/bc-store/src/lib.rs) implementuje port `StateStore` z `bc-engine`. Zadanie pośredniczące w silniku ([`pump.rs`](../crates/bc-engine/src/pump.rs)) zapisuje prompt przed przekazaniem go agentowi, zgody i wynik przed pokazaniem ich w UI, a tekst partiami co 500 ms i zawsze przed końcem tury. Nieudany zapis zatrzymuje agenta. Przy otwarciu bazy otwarte tury dostają stan `interrupted`. Schemat 1 to podzbiór modelu z §6.3: `threads`, `runs` (prompt, odpowiedź, stan; unikalne `(thread_id, seq)`, identyfikator tury pełni rolę klucza komendy) i `permissions`. `turn_items`, kolejka, szkice i dziennik zmian dojdą z funkcjami, które ich potrzebują. Zamknięcie rozmowy w UI archiwizuje wątek. Sprawdzone: testy `bc-store` (powtórzony start, restart, wycofanie partii, nowszy schemat, druga instancja), testy ACP z `MemoryStore`, sonda `--live` i `--permission` z Claude Code zapisująca do SQLite oraz zrzut okna z historią wczytaną z bazy po restarcie.

**M0b, etap 2: projekt i wznowienie sesji (12 grudnia 2026 r.).** Wątek ma folder projektu albo własny, trwały katalog `data/scratch/<wątek>` zamiast katalogu tymczasowego (`Workdir` w `bc-engine`, tworzony przez `bc-platform`). Silnik zapamiętuje identyfikator sesji agenta (`BindSession`); przy kolejnym połączeniu `bc-agent` wysyła `session/load`, gdy agent zgłasza `loadSession`, a w razie braku obsługi lub błędu otwiera nową sesję i UI to oznacza. Odtwarzana przez agenta historia jest pomijana, bo transkrypt pochodzi z naszej bazy. Schemat 2 dodaje `threads.project` i `threads.agent_session`; przed migracją powstaje kopia `state-v1-<czas>.db` (`VACUUM INTO`). Sprawdzone na żywo (`acp_probe -- "<profil>" --resume`, druga sesja pyta o słowo z pierwszej): Claude Code ✅, Kilo Code ✅, Codex do powtórzenia po odblokowaniu limitu. Testy bez kont: `session/load` z pominięciem odtworzenia, brak `loadSession`, nieudane ładowanie, migracja 1 → 2 z kopią.

**AGT-09: tryby agenta (12 grudnia 2026 r.).** `bc-agent` czyta opcję konfiguracji kategorii `mode` z `session/new` lub `session/load`, a gdy jej nie ma, starsze pole `modes`. Zmiana idzie przez `session/set_config_option` (z potwierdzeniem bieżącej wartości) albo `session/set_mode`. Powiadomienia `current_mode_update` i `config_option_update` ze zmianą trybu przez samego agenta trafiają do UI także poza turą. Sesja przyjmuje polecenie `SetMode` tylko między turami. Wybrany tryb jest zapisywany w wątku (schemat 3, `threads.mode`) i włączany przed pierwszym promptem nowej sesji. Gdy agent odrzuci ten tryb, sesja kończy się, zanim prompt dotrze do agenta. Tryb, którego agent już nie oferuje, jest pomijany, a UI pokazuje faktyczny tryb. Niczego nie emulujemy: nazwy, opisy i identyfikatory pochodzą od agenta, a zgody na narzędzia nadal pyta agent. Sprawdzone na żywo (`acp_probe -- "<profil>" --modes`: lista, przełączenie tam i z powrotem, nowa sesja w innym trybie): Claude Code ✅ (`default`, `acceptEdits`, `plan`, `auto`, `bypassPermissions`; domyślnie `auto`), Codex ✅ (`read-only`, `workspace-write`, `agent`, `agent-full-access`), Kilo Code ✅ (tryby pracy `code`, `ask`, `debug`, `orchestrator`, `plan`, nie uprawnień).

**AGT-07, AGT-08, CMP-06: model, rozumowanie i tryb per wątek (12 grudnia 2026 r.).** Tryb, model i poziom rozumowania to jedno pojęcie ustawienia sesji (`Setting::{Mode, Model, Effort}`). `bc-agent` czyta opcje konfiguracji kategorii `mode`, `model` (także bez kategorii o identyfikatorze `model`) i `thought_level`, z grupami nazwanymi przez agenta. Po każdej zmianie bierze pełną listę z odpowiedzi `session/set_config_option`, bo nowy model może dodać, zmienić albo usunąć poziomy rozumowania (Kilo usuwa opcję dla modeli bez rozumowania). Nowa sesja włącza wybór wątku w kolejności model, rozumowanie, tryb. Wartości, których agent już nie oferuje, pomija, a UI mówi, co działa zamiast nich. Odmowa agenta kończy sesję przed promptem. Wybór jest zapisywany w wątku (schemat 5: `threads.mode`, `model`, `effort`). Nowe rozmowy zaczynają z ostatnim wyborem dla danego agenta. Composer pokazuje model z logo dostawcy i wyszukiwarkę przy długiej liście. Usuwa też wspólny przedrostek dostawcy, np. „Kilo Gateway/”. Rozumowanie jest ukryte, gdy model nie daje wyboru. Sprawdzone na żywo (`acp_probe -- "<profil>" --settings`: każda lista, przełączenie tam i z powrotem, nowa sesja z innym modelem, rozumowaniem i trybem): Claude Code ✅ (14 modeli, 6 poziomów), Codex ✅ (9 modeli, 6 poziomów), Kilo Code ✅ (413 modeli; rozumowanie zależne od modelu).

Dla każdej próby zapisujemy rewizję aplikacji, wersję systemu, CPU, backend okna, wersję adaptera i protokołu, wynik oraz link do raportu bez treści rozmów i poświadczeń.

**Na każdej zmianie w CI.** Natywny runner każdego systemu buduje workspace z `--locked` i uruchamia testy. Formatowanie i Clippy są wymagane. Wraz z kolejnymi pakietami dochodzi kontrola grafu zależności z `cargo metadata`, osobna budowa z WebView i bez niego oraz poniższe testy bez kont:

- Symulowana sesja, duplikat komendy, nieaktualna rewizja, spóźniona wiadomość, dwie zgody w różnych wątkach i Stop w oczekiwaniu na zgodę.
- Awaria przed zatwierdzeniem, po zapisie zadania, po wysłaniu oraz podczas migracji. Ponowne otwarcie rzeczywistej bazy na dysku, brak podwójnego promptu i brak odtworzenia wygasłej zgody.
- Agenci odtwarzani z transkryptów. Błędne JSON-RPC, zerwanie strumienia, pełna kolejka, brak opcjonalnej funkcji, nadmiar stderr i brak odpowiedzi na Stop.
- Dwa projekty, repozytorium bez commita, worktree, nazwy ze spacjami i Unicode, zmiana na dysku przy niezapisanym buforze, usunięcie pliku i próba wyjścia poza katalog.
- Zmiana pojedynczego tokenu, brakująca baza, cykliczne dziedziczenie, błędna paleta, cofnięcie podglądu oraz zapis przez zmianę nazwy pliku.
- DSK-03 na lokalnych danych testowych. Brak wydania, `0.10.0` po `0.9.9`, wersja testowa na kanale stabilnym, zły system lub CPU, podrobiony manifest, uszkodzony plik, zerwanie pobierania i próba instalacji starszej wersji.

**Przed wydaniem na natywnych pulpitach.** Uruchomienie z ikony na czystym profilu. Instalacja lub wskazanie agenta, logowanie i dwie tury we wspólnym kontekście. Zgoda, odmowa i anulowanie podczas pracy, zmiana pliku w testowym repo, sprawdzenie diffu, restart, odczyt historii oraz brak niechcianych potomków po zamknięciu. Próba z wyłączoną siecią i z niedostępnym magazynem sekretów. Brak funkcji opcjonalnej wymaga czytelnej informacji, bez udawania powodzenia.

Na każdym pulpicie sprawdzamy jeszcze skróty, wpisywanie polskich znaków, IME, przeciąganie pliku, schowek, skalowanie, przejście między monitorami, podgląd motywu i odzyskanie wyglądu po błędzie. Próby z prawdziwymi agentami wykonujemy w kontrolowanym środowisku testowym z osobnymi kontami i limitem kosztów, poza publicznym zadaniem CI.

**Próba DSK-03 na każdym pulpicie.** Zainstalować wersję N z testowego instalatora. Przygotować wątek, szkic i własny motyw. Opublikować N+1 w odizolowanym repozytorium testowym. Poniższe scenariusze muszą przejść na każdym systemie.

1. Aktualizacja pobiera się bez ręcznego otwierania przeglądarki. Utrata sieci lub brak miejsca pozostawia działającą wersję N.
2. Aktywna tura, zgoda, niezapisany plik i anulowanie zamknięcia nie powodują wymuszonego restartu. Dwa okna inicjują tylko jedno pobranie.
3. „Uruchom ponownie teraz” otwiera N+1. W oddzielnej próbie zwykłe wyjście kończy aplikację i dopiero następne uruchomienie otwiera N+1. Historia, szkic i motyw pozostają dostępne. Żaden prompt nie jest wysłany powtórnie.
4. Wariant z kontrolowaną awarią migracji lub startu przed otwarciem okna przywraca działającą wersję N. Po ponownym uruchomieniu klient nie wpada w pętlę instalacji.

<a id="zrodla"></a>

## 11. Źródła i ślad weryfikacji

- W [T3 Code 7b8f7bb9](https://github.com/pingdotgg/t3code/tree/7b8f7bb9a39d253039b16cc0f9410ccc8bddf302) podstawą decyzji są [architektura](https://github.com/pingdotgg/t3code/blob/7b8f7bb9a39d253039b16cc0f9410ccc8bddf302/docs/internals/01_architecture.md), [ograniczenia wydajności](https://github.com/pingdotgg/t3code/blob/7b8f7bb9a39d253039b16cc0f9410ccc8bddf302/docs/internals/16_performance-regressions.md), [kontrakt providera](https://github.com/pingdotgg/t3code/blob/7b8f7bb9a39d253039b16cc0f9410ccc8bddf302/packages/provider-core/src/server/ProviderAdapter.ts) i [obsługa rejestru ACP](https://github.com/pingdotgg/t3code/tree/7b8f7bb9a39d253039b16cc0f9410ccc8bddf302/packages/provider-acp-registry/src/server).
- Katalog oparto też na `apps/docs`, `apps/web`, `apps/desktop`, `packages/contracts/src/{orchestrationV2,keybindings}.ts`, `apps/server/src/orchestration-v2` i `apps/server/src/mcp/toolkits` tej samej rewizji. Przegląd dotyczy decyzji projektowych i zgodności katalogu. Nie obejmował uruchomienia każdej funkcji T3.
- [Zed 002a87ba](https://github.com/zed-industries/zed/tree/002a87ba0982b2112a7afdd6afa9e3b03d25e83a/crates) dostarcza przykładów organizacji `workspace`, `project_panel`, `agent_servers`, `acp_thread`, `terminal`, `git` i `settings`.
- Prototyp korzysta z `gpui-kit`, `gpui-component` i `gpui-webview` w wersji 0.13.0 oraz `gpui-pre` 0.3.16. Zweryfikowano lokalne manifesty, [format motywów](https://docs.rs/crate/gpui-component/0.13.0/source/src/theme/schema.rs), [rejestr](https://docs.rs/crate/gpui-component/0.13.0/source/src/theme/registry.rs) i README widoku przeglądarki. Po aktualizacji bibliotek ponawiamy testy zgodności.
- Odnośniki do specyfikacji i rejestrów przy odpowiednich decyzjach są źródłami zmiennymi. Rejestr i przykłady nie zastępują manifestu przetestowanych wersji.
