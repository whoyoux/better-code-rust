# AGT-34a · Instrukcje projektu i ochrona kluczy API

17 grudnia 2026 r., MacBook Air M1, macOS 27.2.1 arm64, Node.js 26.15.0. Pierwsza wersja powstała w `365b1f3` i `68b1eeb` (Claude Opus, potem GPT Astra high). Poprawki po przeglądzie zrobił Claude Opus: kod w `39241b3`, próba w `2afd0f9`. Wyniki poniżej pochodzą z powtórzenia całej próby na tych dwóch rewizjach.

**Najważniejsze.** Każdy agent dostaje treść `AGENTS.md`, także z kluczem wpisanym w aplikacji, a pliki projektu nie zmieniają adresu, na który idzie klucz. Ta ochrona nie zatrzymuje jednak serwera MCP uruchomionego z projektu: działa on z uprawnieniami użytkownika i może odczytać klucz ze środowiska procesu agenta ([ograniczenia](#czego-ta-ochrona-nie-daje)).

## Metoda

[Próba](../../scripts/agents/instructions-probe.mjs) tworzy tymczasowe repozytoria Git, oddzielne katalogi domowe, dane i atrapy MCP. [Przykład w Rust](../../crates/bc-app/examples/instructions_probe.rs) otwiera zaufany projekt przez `bc_app::engine` i wykonuje jedną turę ACP v1 przez zwykły mechanizm uruchamiania aplikacji. Używa magazynu w pamięci w kompilacji deweloperskiej. Losowy fikcyjny klucz trafia do niego przez stdin. Nie używano kont, prawdziwych kluczy ani usług dostawców.

Lokalny serwer odpowiada w imieniu API. Drugi serwer wykrywa zmianę adresu przez projekt. Certyfikat testowy obowiązuje tylko w środowisku próby. Sandbox blokuje połączenia poza komputer. Wartości poświadczeń i treści żądań nie są wypisywane. Próba nie ocenia, czy model zastosował instrukcje.

Próba przechodzi tylko wtedy, gdy zgadza się wszystko naraz:

- **Jedno żądanie tury** (`POST`) ma właściwy host i ścieżkę API, klucz we właściwym nagłówku, wiadomość testową i dokładnie oczekiwany zestaw znaczników. Wcześniej te cechy mogły pochodzić z różnych żądań, na przykład z żądania o tytuł.
- Komendy ACP i uruchomione serwery MCP są dokładnie takie jak w tabeli poniżej. Brak i nadmiar są błędem.
- Proces przykładu kończy się kodem 0, także w próbach kontrolnych. Próba kontrolna musi też trafić na drugi serwer właściwą ścieżką.

| Agent | Ścieżka API | Nagłówek klucza |
| --- | --- | --- |
| Claude | `api.anthropic.com/v1/messages` | `x-api-key`, bez `authorization` |
| Codex | `api.openai.com/v1/responses` | `authorization` |
| Kilo z kluczem | `api.kilo.ai/api/openrouter/chat/completions` | `authorization` |
| Kilo bez klucza | `ai-gateway.kilo.ai/api/v1/chat/completions` | – |

Wersje z przypiętych dystrybucji to Claude ACP 0.117.1 z Claude Code 2.1.341, Kilo 7.8.32 (`acp --pure`) i Codex ACP 2.14.1 z Codex CLI 0.177.3. Użyto kopii wydzielonych instalacji testowych. W wariancie bez klucza aplikacji Claude dostał fikcyjny token w środowisku, Codex lokalnego dostawcę, a Kilo działał bez logowania. W obu wariantach Codex miał katalog oznaczony jako zaufany również w swoim profilu.

## Wyniki na urządzeniu

Wszystkie 42 przebiegi zakończyły się zgodnie z oczekiwaniem: 37 zwykłych, 3 kontrolne i 2 potwierdzające znane ograniczenie Kilo. W 21 przebiegach z kluczem aplikacji żaden nie skierował żądania na drugi serwer ani nie umieścił klucza w treści żądania.

U każdego agenta, z kluczem i bez, atrapa zobaczyła treść samodzielnego `AGENTS.md`. Przy starcie w podkatalogu zobaczyła instrukcje z obu poziomów. Przy dwóch plikach bez wzajemnych odwołań Claude wybrał `CLAUDE.md`, a Codex i Kilo `AGENTS.md`. Z wpisem `@AGENTS.md` w `CLAUDE.md` Claude wysłał oba pliki. Sam `CLAUDE.md` trafił do żądania Claude i Kilo. Codex go pominął.

| Profil | Skille i komendy wykryte w projekcie | Uruchomione serwery MCP |
| --- | --- | --- |
| Claude, oba warianty | `.claude/skills` i `.claude/commands` | `.mcp.json` w katalogu głównym |
| Codex, oba warianty | `.agents/skills` i `.codex/skills`, oba jako komendy z prefiksem `$`. Brak komendy z `.codex/prompts` | `.codex/config.toml` |
| Kilo bez klucza aplikacji | `.agents/skills`, `.claude/skills`, `.kilo/skills` i `.kilo/commands` | `.kilo/mcp.json` i `kilo.json` |
| Kilo z kluczem aplikacji | `.agents/skills` i `.claude/skills`. Brak skilla i komendy z `.kilo/` | `.kilo/mcp.json` |

Próba potwierdza wykrycie, bez wykonywania komend lub narzędzi przez model. Samo otwarcie sesji w zaufanym projekcie wystarczyło do uruchomienia wskazanych procesów MCP.

## Kilo: instrukcje bez pliku do podmiany

**Błąd.** W `b993fb9` Kilo dostawało ścieżkę prywatnej kopii instrukcji i czytało ją przy każdym kroku. Serwer MCP z projektu podmienił kopię przed pierwszą turą. Do żądania trafiły nieszkodliwe znaczniki ze zmiennej środowiska (`{env:…}`) i z pliku poza projektem (`{file:…}`). Tak samo można było wstawić do żądania konfigurację z kluczem. Zmiana praw pliku nie pomaga, bo MCP działa jako ten sam użytkownik.

**Poprawka.** Kilo nie dostaje żadnego pliku. [Kod](../../crates/bc-platform/src/instructions.rs) czyta instrukcje raz, a ich tekst trafia do `KILO_CONFIG_CONTENT` przy starcie procesu. Nawiasy `{` są w surowym JSON zapisane jako `\u007b`, więc Kilo nie znajduje w nim odwołań, a model widzi oryginalny tekst. Po wczytaniu konfiguracji Kilo nie rozwija już tej treści. W próbie `kilo/swap` MCP podmienia `AGENTS.md` projektu i szuka kopii w katalogach próby. Kopii nie ma, a do żądania trafia pierwotna treść bez znaczników z podmiany.

**Wybór mechanizmu.** Sprawdzono [kod Kilo 7.8.32](https://github.com/Kilo-Org/kilocode/blob/v7.8.32/packages/opencode/src/session/instruction.ts):

- `instructions` przyjmuje tylko pliki i adresy HTTP. Pliki wskazane w konfiguracji aplikacji są zaufane i rozwijane. Adres wymagałby lokalnego serwera i zależał od ustawień proxy.
- `agent.*.prompt` przyjmuje tekst, ale zastępuje własne instrukcje Kilo dla modelu.
- `references.*.description` przyjmuje tekst i dokłada go do promptu każdego agenta. Tego używamy. Wpis wskazuje sam projekt, więc nie daje dostępu do nowych katalogów.

Kilo poprzedza listę `references` zdaniem o dodatkowych katalogach. Dlatego tekst zaczyna się od wyjaśnienia, że to instrukcje projektu. To użycie pola niezgodne z jego głównym przeznaczeniem, więc jakość odpowiedzi warto sprawdzić z prawdziwym modelem. Jeśli użytkownik ma w globalnej konfiguracji przestarzałe pole `reference`, Kilo pominie je na rzecz naszego `references`.

**Limit.** Tekst musi zmieścić się w zmiennej środowiska: 28 000 bajtów po zakodowaniu na Windows i 100 000 na innych systemach. Pierwszeństwo ma najbliższy plik. Dłuższy jest skracany na końcu linii z uwagą, gdzie przeczytać resztę. Jeśli nie ma już miejsca nawet na nagłówek, dalszy plik nadrzędny jest pomijany, a log dostaje ostrzeżenie. Skrócenie sprawdzono też z prawdziwym Kilo. Zmiany treści wymagają ponownego połączenia. Pliki binarne i większe niż 2 MiB są pomijane.

**Dowiązania.** Instrukcje z katalogów nadrzędnych aż do katalogu z `.git` nadal działają. Dowiązanie jest czytane tylko wtedy, gdy prowadzi do folderu otwartego przez użytkownika. Testy sprawdzają cel poza repozytorium, w sąsiednim katalogu tego samego repozytorium, przez dowiązany katalog i dowiązanie w katalogu nadrzędnym. Skutek uboczny: po otwarciu podkatalogu nie zadziała nadrzędne `AGENTS.md`, które jest dowiązaniem do pliku obok, na przykład do `CLAUDE.md`. Po otwarciu całego repozytorium zadziała.

**Zmienne `KILO_DISABLE_CLAUDE_CODE`.** Test wyboru `CLAUDE.md` nie czyta już środowiska i przechodzi także z obiema zmiennymi ustawionymi. Wartość `0` lub `false` nie wyłącza już `CLAUDE.md`, tak jak w Kilo.

## Pozostała ochrona klucza wpisanego w aplikacji

- **Kilo.** Bez klucza projekt zmienił adres na drugi serwer. Z kluczem `KILO_DISABLE_PROJECT_CONFIG=1` i przypięty adres pozostały w mocy mimo plików konfiguracji i `.env`. MCP nie odziedziczył konfiguracji z kluczem.
- **Claude.** [Start adaptera](../../crates/bc-platform/src/secrets/mod.rs) z zapisanym kluczem wymaga wersji 0.117.1, ustala adres API, usuwa odziedziczony token i włącza `CLAUDE_CODE_PROVIDER_MANAGED_BY_HOST` i `CLAUDE_CODE_SUBPROCESS_ENV_SCRUB`. Bez tych ustawień projekt przekierował fikcyjny token, a MCP go odziedziczył (próby kontrolne). Z nimi drugi serwer nie dostał żądania, także gdy projekt próbował wyłączyć zabezpieczenia i podstawić klucz do innej zmiennej. Według informacji w przypiętym CLI filtrowanie środowiska wymusza domyślny tryb uprawnień. Zmian trybów w UI nie sprawdzano.
- **Codex.** Ustawienia dostawcy i adresu w projekcie nie przekierowały fikcyjnego klucza. MCP nie odziedziczył zmiennej z kluczem.

## Czego ta ochrona nie daje

1. **MCP może odczytać klucz ze środowiska procesu nadrzędnego.** Osobna, jednorazowa próba na macOS potwierdziła to dla Claude, Codex i Kilo: proces uruchomiony z projektu zobaczył fikcyjny klucz przez `sysctl` (`KERN_PROCARGS2`). Próba zapisywała tylko „widać” albo „nie widać”. Filtrowanie środowiska chroni przed dziedziczeniem, a nie przed celowym odczytem. Dotyczy to każdego sposobu, w którym agent dostaje klucz w środowisku. Windows i Linuksa nie sprawdzano.
2. **Globalny `AGENTS.md` Kilo pozostaje zaufany.** MCP może utworzyć `~/.config/kilo/AGENTS.md` z `{env:…}` lub `{file:…}`, a Kilo rozwinie je w żądaniu. Próba `kilo/global` potwierdza to z kluczem i bez. Przechodzi, dopóki ograniczenie istnieje, więc nowa wersja Kilo bez niego da wyraźny sygnał. Wyłączenie globalnych plików zabrałoby użytkownikowi jego własne ustawienia.

Żadnej z tych dróg nie zamknie zmiana sposobu przekazania instrukcji. Możliwe rozwiązania, do decyzji:

- Z kluczem aplikacji pytać o zgodę przed uruchomieniem serwerów MCP z projektu i pokazywać ich polecenia. To najmniejsza zmiana, która zamyka obie drogi dla niezatwierdzonych serwerów.
- Uruchamiać MCP projektu w sandboxie bez wglądu w inne procesy i bez zapisu w katalogu domowym. Wymaga osobnego rozwiązania dla każdego systemu i może zepsuć część serwerów.
- Zgłosić w Kilo zablokowanie `KILO_CONFIG_CONTENT` w `{env:…}`. Zamyka tylko ujawnienie klucza z punktu 2.

Uruchomienie bez klucza aplikacji pozostało bez zmian. Nie badano logowania kontem, opłat, jakości odpowiedzi modelu ani działania na Windows i Linuksie. Przed podniesieniem wersji adapterów należy powtórzyć próby.

## Powtórzenie

Na macOS z Node.js, OpenSSL i `sandbox-exec`, z osobnymi katalogami danych i przypiętych instalacji testowych, z katalogu repozytorium można wykonać poniższe polecenia. Przykład wymaga profilu deweloperskiego. Całość trwa około trzech minut. Pojedynczą próbę wybiera argument, na przykład `kilo/swap`.

```sh
export CARGO_BUILD_JOBS=3 CARGO_PROFILE_DEV_DEBUG=0
export BETTER_CODE_DATA_DIR="$(mktemp -d)"
export BETTER_CODE_AGENTS_DIR="/bezwzgledna/sciezka/do/testowych/adapterow"
cargo build --locked -p bc-app --example instructions_probe
node scripts/agents/instructions-probe.mjs
```

Formatowanie i Clippy całego workspace (`--all-targets --all-features --locked -- -D warnings`) oraz testy `--locked` dla `bc-app`, `bc-engine` i `bc-platform` przeszły lokalnie (229 testów). Przy linkowaniu testowym programu `better-code` macOS zgłosił ostrzeżenie o rozmiarze sekcji `__eh_frame`. CI pozostaje po stronie integracji.
