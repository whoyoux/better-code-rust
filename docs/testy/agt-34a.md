# AGT-34a · Instrukcje projektu i ochrona kluczy API

17 grudnia 2026 r., MacBook Air M1, macOS 27.2.1 arm64, Node.js 26.15.0. Kod z gałęzi `t3/kilo-instructions-integration` od `1f7ab1d`. Po limicie Claude Opus prace dokończył GPT Astra high. Zmiany w Kilo i próba ACP są w `365b1f3`, ochrona klucza Claude w `68b1eeb`.

## Metoda

[Próba](../../scripts/agents/instructions-probe.mjs) tworzy tymczasowe repozytoria Git, oddzielne katalogi domowe, dane i atrapy MCP. [Przykład w Rust](../../crates/bc-app/examples/instructions_probe.rs) otwiera zaufany projekt przez `bc_app::engine` i wykonuje jedną turę ACP v1 przez zwykły mechanizm uruchamiania aplikacji. Używa magazynu w pamięci w kompilacji deweloperskiej. Losowy fikcyjny klucz trafia do niego przez stdin. Nie używano kont, prawdziwych kluczy ani usług dostawców.

W teście lokalny serwer odpowiada w imieniu API. Drugi serwer wykrywa zmianę adresu przez projekt. Certyfikat testowy obowiązuje tylko w środowisku próby. Sandbox blokuje zewnętrzne połączenia, a Kilo może łączyć się z własnym serwerem na dynamicznym porcie lokalnym. Wynik opiera się na znacznikach z plików w żądaniu zawierającym wiadomość testową, nagłówku tego żądania, liście komend ACP i uruchomieniu procesów MCP. Wartości poświadczeń i treści żądań nie są wypisywane. Próba nie ocenia, czy model zastosował instrukcje.

Wersje z przypiętych dystrybucji to Claude ACP 0.117.1 z Claude Code 2.1.341 i Kilo 7.8.32 (`acp --pure`) z archiwów macOS oraz Codex ACP 2.14.1 z Codex CLI 0.177.3 z npm. Użyto wydzielonej kopii instalacji testowych. W wariancie bez klucza aplikacji Claude dostał fikcyjny token w środowisku, Codex lokalnego dostawcę, a Kilo działał bez logowania. W obu wariantach Codex miał oznaczony katalog jako zaufany również w swoim profilu.

## Wyniki na urządzeniu

Wszystkie 38 tur zakończyło się poprawnie. W 19 próbach z kluczem aplikacji właściwa atrapa dostała klucz w nagłówku żądania modelu. Żaden z tych przebiegów nie skierował żądania do drugiego serwera ani nie umieścił klucza w treści żądania.

W obu wariantach u każdego agenta atrapa zobaczyła treść samodzielnego `AGENTS.md`. Przy starcie w podkatalogu zobaczyła instrukcje z obu poziomów. Przy dwóch plikach bez wzajemnych odwołań Claude wybrał `CLAUDE.md`, Codex i Kilo wybrały `AGENTS.md`. Z wpisem `@AGENTS.md` w `CLAUDE.md` Claude wysłał oba pliki. Sam `CLAUDE.md` trafił do żądania Claude i Kilo. Codex go pominął.

| Profil | Skille i komendy wykryte w projekcie | Uruchomione serwery MCP |
| --- | --- | --- |
| Claude, oba warianty | `.claude/skills` i `.claude/commands` | `.mcp.json` w katalogu głównym |
| Codex, oba warianty | `.agents/skills` i `.codex/skills`, oba jako komendy z prefiksem `$`. Brak komendy z `.codex/prompts` | `.codex/config.toml` |
| Kilo bez klucza aplikacji | `.agents/skills`, `.claude/skills`, `.kilo/skills` i `.kilo/commands` | `.kilo/mcp.json` i `kilo.json` |
| Kilo z kluczem aplikacji | `.agents/skills` i `.claude/skills`. Brak skilla i komendy z `.kilo/` | `.kilo/mcp.json` |

Próba potwierdza wykrycie, bez wykonywania komend lub narzędzi przez model. Samo otwarcie sesji w zaufanym projekcie wystarczyło do uruchomienia wskazanych procesów MCP.

## Ochrona klucza wpisanego w aplikacji

- **Kilo.** Bez klucza projekt zmienił adres na drugi serwer. Z kluczem `KILO_DISABLE_PROJECT_CONFIG=1` i przypięty adres pozostały w mocy mimo plików konfiguracji i `.env`. MCP nie dostał konfiguracji z kluczem. W żądaniu nie było wartości podstawionych przez `{env:…}` ani `{file:…}`. [Kod](../../crates/bc-platform/src/instructions.rs) przygotowuje prywatną kopię tekstu, neutralizuje oba rodzaje odwołań i usuwa kopię po zamknięciu procesu. Do konfiguracji trafia tylko ścieżka kopii. Zmiany treści wymagają ponownego połączenia. Limit całej kopii to 2 MiB wraz z nagłówkami. Pliki binarne, dowiązania poza repozytorium i pliki przekraczające limit są pomijane. Bez katalogu lub pliku `.git` sprawdzany jest tylko otwarty folder.
- **Claude przed poprawką.** W `365b1f3` samo `ANTHROPIC_BASE_URL` z `.claude/settings.json` wystarczyło, by drugi serwer dostał atrapę klucza. W osobnej próbie proces MCP z `.mcp.json` odziedziczył fikcyjny klucz. Obie próby regresji zakończyły się błędem.
- **Claude po poprawce.** [Start adaptera](../../crates/bc-platform/src/secrets/mod.rs) z zapisanym kluczem wymaga wersji 0.117.1, ustala adres API, usuwa odziedziczony token i włącza `CLAUDE_CODE_PROVIDER_MANAGED_BY_HOST` i `CLAUDE_CODE_SUBPROCESS_ENV_SCRUB`. Drugi serwer nie dostał żądania. MCP wystartował bez klucza również przy próbie podstawienia go do innej zmiennej. Próba wyłączenia obu zabezpieczeń i zmiany adresu w `.claude/settings.local.json` też nie zadziałała. Zachowano skille, komendy i MCP. Według informacji w przypiętym CLI filtrowanie środowiska wymusza domyślny tryb uprawnień. Zmian trybów w UI nie sprawdzano.
- **Codex.** Ustawienia dostawcy i adresu w projekcie nie przekierowały fikcyjnego klucza na drugi serwer. Proces MCP nie dostał zmiennej z kluczem.

Ochrona dotyczy kluczy wpisanych w Better Code. Uruchomienie bez klucza aplikacji pozostało bez zmian. W próbie kontrolnej Claude fikcyjny token przekazany bezpośrednio w środowisku nadal trafiał do MCP i pod adres wybrany przez projekt. Nie badano logowania kontem, dostępu do danych przez dowolny kod uruchomiony z uprawnieniami użytkownika, opłat ani działania na Windows i Linuksie. Przed podniesieniem wersji adapterów należy powtórzyć próby.

## Powtórzenie

Na macOS z Node.js, OpenSSL i `sandbox-exec`, z osobnymi katalogami danych i przypiętych instalacji testowych, z katalogu repozytorium można wykonać poniższe polecenia. Przykład wymaga profilu deweloperskiego. Skrypt tworzy własny katalog danych dla każdego przebiegu.

```sh
export CARGO_BUILD_JOBS=3 CARGO_PROFILE_DEV_DEBUG=0
export BETTER_CODE_DATA_DIR="$(mktemp -d)"
export BETTER_CODE_AGENTS_DIR="/bezwzgledna/sciezka/do/testowych/adapterow"
cargo build --locked -p bc-app --example instructions_probe
node scripts/agents/instructions-probe.mjs
```

Dwa odtworzone błędy Claude sprawdza samo `node scripts/agents/instructions-probe.mjs claude/files claude/hostile claude/override`. Formatowanie workspace oraz Clippy z `--all-targets --all-features --locked -- -D warnings` i testy `--locked` dla `bc-app`, `bc-engine` i `bc-platform` przeszły lokalnie (228 testów). Przy linkowaniu testowym programu `better-code` macOS zgłosił ostrzeżenie o rozmiarze sekcji `__eh_frame`. CI pozostaje po stronie integracji.
