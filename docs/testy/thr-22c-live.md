# THR-22c · Próba subagentów Claude i Codex na Macu

17 grudnia 2026 r. · macOS 27.2.1 arm64, Apple M1 · Better Code [`86aa47b`](https://github.com/whoyoux/better-code-rust/commit/86aa47b63e300835112be88cc6c10a7764637311) · ACP v1 przez stdio · SQLite · bez okna GPUI.

**Codex** uruchomił jednego subagenta. Po ponownym otwarciu bazy zachowały się jego polecenie, odpowiedź i powiązanie z wywołaniem u rodzica. **Claude** zgłosił wyczerpanie limitu przed delegowaniem. Obsługa subagentów Claude pozostaje do sprawdzenia.

## Metoda

Za zgodą właściciela tymczasowy przykład pakietu `bc-app` wysłał po jednym krótkim poleceniu przez `EngineHandle` i `AcpDriver`. Każda usługa dostała osobny pusty katalog projektu. Zadanie wymagało przekazania jednej operacji tekstowej jednemu subagentowi, poczekania na wynik i zwrócenia go bez użycia plików ani innych narzędzi. Oba katalogi pozostały puste. Nie było próśb o zgodę ani ponowień.

- Instalator `install_agents` zainstalował przypięte adaptery w wydzielonym `BETTER_CODE_AGENTS_DIR`. Baza trafiła do osobnego `BETTER_CODE_DATA_DIR`.
- Oba CLI potwierdziły istniejące logowanie. Sonda uruchamiała adaptery przez `LocalLauncher.launch` jak w trybie `--usage-live` przykładu `acp_probe`, bez odczytu kluczy aplikacji i bez przekazywania zmiennych z poświadczeniami.
- Sonda porównała rodzaje i kolejność aktualizacji ACP ze zdarzeniami silnika. Po zakończeniu procesów osobny proces otworzył tę samą bazę i odczytał listę rozmów, tury, subagentów oraz ich historie. Nie zapisywano surowych ramek w logach. Po próbie usunięto sondę i wydzielone katalogi.

## Codex

Adapter `codex-acp` 2.14.1, Codex CLI 0.177.3, Node.js 26.15.1, model rodzica `gpt-5.6-luna`, wysiłek `low`.

1. W sesji rodzica pierwsze `subagent_update` poprzedziło `tool_call`. Silnik pokazał najpierw `unconfirmed`, potem `running`. Kolejne aktualizacje dostarczyły `capabilities.cancel` i model. Po nadejściu wywołania silnik powiązał je z tym samym dzieckiem.
2. W odrębnej sesji dziecka dotarły `session_message` z poleceniem rodzica oraz dwa `agent_message_chunk`. Silnik przekazał je jako wiadomość przychodzącą i dwa fragmenty odpowiedzi. Dziecko nie wywołało narzędzi.
3. Adapter zgłosił `idle` z `stopReason=end_turn`. Silnik oznaczył dziecko jako `completed`, a kolejna aktualizacja wyłączyła możliwość zatrzymania. Wywołanie rodzica przeszło do `Done`, tura zakończyła się powodzeniem.
4. Po ponownym otwarciu SQLite widać jedną turę Codexa i jedno bezpośrednie dziecko. Zgadzały się odnośniki do sesji, tury i wywołania rodzica. Historia dziecka zaczynała się od jednej niepustej wiadomości od rodzica. Odpowiedź dziecka, jej podgląd i odpowiedź rodzica zgadzały się z oczekiwanym wynikiem. Czas dziecka według bazy wyniósł 1,897 s i mieścił się w czasie tury rodzica (11,603 s). Dziecko nie pojawiło się osobno na liście rozmów.

## Claude

Natywny `claude-agent-acp` 0.117.1 dla macOS arm64, model rodzica `haiku`, wysiłek `low`.

Po udanym `session/new` i rozpoczęciu tury adapter przesłał fragment z informacją o wyczerpaniu limitu i jego odnowieniu, a następnie błąd JSON-RPC `-32603`. Brak wywołań narzędzi i `subagent_update`. Po ponownym otwarciu SQLite była jedna tura Claude ze stanem `interrupted` i bez dzieci. Nie było błędu wymaganego logowania (`-32000`). Ta próba nie rozstrzyga dostępności delegowania.

**Rozbieżność w obsłudze limitu.** Sam kod `-32603` oznacza błąd wewnętrzny. O limicie świadczyła treść komunikatu dostawcy. [Funkcja `is_limit`](../../crates/bc-agent/src/lib.rs#L608) rozpoznaje kod `-32003` i cztery zwroty, z których żaden nie wystąpił w tym komunikacie. W konsekwencji silnik zakończył połączenie i zapisał przerwanie. Rozpoznany limit [kończy turę stanem `failed` i zachowuje sesję](../../crates/bc-agent/src/lib.rs#L1017). Warto dodać test na atrapie dla tego wariantu odpowiedzi Claude i oddzielnie sprawdzić delegowanie po odnowieniu limitu.

## Zakres weryfikacji

Próba objęła protokół, zdarzenia silnika i lokalny zapis. Nie obejmowała `session/load`, okna aplikacji, faktycznego użycia Stop, równoległych lub zagnieżdżonych subagentów ani innych systemów. Dla Codexa potwierdzono dostępność anulowania w trakcie pracy.

Lokalnie z tymczasowym przykładem przeszły `cargo fmt --all -- --check`, `cargo clippy --locked -p bc-app --all-targets --all-features -- -D warnings` oraz `cargo test --locked -p bc-app` (34 testy). Linker podczas testów ostrzegł o rozmiarze sekcji `__eh_frame`. Ustawiono `CARGO_BUILD_JOBS=3` i `CARGO_PROFILE_DEV_DEBUG=0`. Sprawdzono też `git diff --check`. Bez zmian produktu i bez uruchamiania CI.
