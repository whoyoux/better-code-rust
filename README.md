# better-code-rust

Better Code to lokalna aplikacja w Rust i GPUI do pracy z agentami Claude, Codex i Kilo Code przez ACP.
W rozmowie możesz przejrzeć zmiany w kodzie i zdecydować, czy pozwolić agentowi zapisać plik.

![Rozmowa z Claude w motywie Catppuccin Mocha. Agent poprawia funkcję i prosi o zgodę na zapis testu.](docs/screenshots/chat.png)

| Zmiany w kodzie obok edytora | Motywy jasne i ciemne |
| --- | --- |
| [![Porównanie zmian, drzewo plików i otwarty plik Rust w motywie Dracula](docs/screenshots/editor.png)](docs/screenshots/editor.png) | [![Ustawienia wyglądu z wybranym motywem Catppuccin Latte i opcją importu z VS Code](docs/screenshots/appearance.png)](docs/screenshots/appearance.png) |

*Zrzuty z macOS na przykładowych danych.*

**[Plan architektury i katalog funkcji](docs/T3-FUNKCJE-I-ARCHITEKTURA-RUST.md)**

- [Podział pakietów i przepływ danych](docs/T3-FUNKCJE-I-ARCHITEKTURA-RUST.md#architektura)
- [Integracja ACP](docs/T3-FUNKCJE-I-ARCHITEKTURA-RUST.md#acp) i [motywy](docs/T3-FUNKCJE-I-ARCHITEKTURA-RUST.md#motywy)
- [Różnice między systemami](docs/T3-FUNKCJE-I-ARCHITEKTURA-RUST.md#platformy)
- [Plan automatycznych aktualizacji z GitHub Releases](docs/T3-FUNKCJE-I-ARCHITEKTURA-RUST.md#aktualizacje)
- [Etapy](docs/T3-FUNKCJE-I-ARCHITEKTURA-RUST.md#plan) i [warunki odbioru](docs/T3-FUNKCJE-I-ARCHITEKTURA-RUST.md#testy)

## Stan projektu

**[Stan etapów i zadania do przekazania](docs/STAN-PRAC.md)** zawiera rewizje,
wyniki prób i [wolne zadania dla agentów](docs/STAN-PRAC.md#zadania-do-przekazania-równolegle).

M0a (próba techniczna) zrobiona na Windows, M0b (pierwszy pełny przepływ) w toku:

| Pakiet | Zawartość |
|---|---|
| [bc-core](crates/bc-core/src/run.rs) | reguły cyklu tury: Stop, wynik agenta, utrata procesu, spóźnione zdarzenia |
| [bc-engine](crates/bc-engine/src/lib.rs) | sesja z jedną aktywną turą, granica między UI a agentem, port zapisu: prompt trafia do bazy przed agentem |
| [bc-store](crates/bc-store/src/lib.rs) | SQLite (WAL, osobny wątek zapisu, migracje, jedna instancja na katalog danych) |
| [bc-agent](crates/bc-agent/src/lib.rs) | klient ACP v1, profile Claude Code, Codex i Kilo Code, wybór modelu, zgody na narzędzia, Stop |
| [bc-platform](crates/bc-platform/src/lib.rs) | uruchamianie adapterów w Job Object / grupie procesów, sprzątanie |
| [bc-ui](crates/bc-ui/src/lib.rs), [bc-app](crates/bc-app/src/main.rs) | okno GPUI: rozmowy, odpowiedzi markdown, karty zgód na narzędzia, composer z wyborem agenta, Ustawienia → Dostawcy (stan, instalacja, logowanie, włączanie), Ustawienia → Wygląd (wybór motywu dla trybu ciemnego i jasnego, zapis w `settings.json`, przeładowanie plików z `themes/` bez restartu, wczytanie motywu VS Code z pliku JSON, 10 wbudowanych popularnych motywów), jasny/ciemny motyw wzorowany na T3 Code ([paleta ról](crates/bc-ui/src/theme.rs)), logo agentów i firm stojących za modelami (np. DeepSeek przez Kilo), zwijane projekty z ikoną (favicon z folderu albo kolorowy monogram) |

Na Windows wszystkie trzy agenty przeszły rzeczywistą turę i Stop przez ACP
([wyniki i znane obejścia dla Kilo](docs/T3-FUNKCJE-I-ARCHITEKTURA-RUST.md#testy)).
Prośby o zgodę na narzędzie pokazują się w rozmowie jako karta z opcjami agenta;
Stop anuluje oczekującą prośbę. Każde wywołanie narzędzia ma w rozmowie własny wiersz,
który rozwija się do wyniku lub różnic w plikach, a karta zgody na zapis pokazuje
proponowaną zmianę. Rozmowy (prompty, odpowiedzi, narzędzia, zgody, wynik tury) są
zapisywane i wracają po ponownym uruchomieniu; tura przerwana zamknięciem aplikacji
jest oznaczona i nigdy nie jest wysyłana drugi raz. Rozmowa może pracować w folderze
projektu (Ctrl+O / ⌘O); bez projektu agent dostaje stały katalog rozmowy w danych
aplikacji. Po ponownym połączeniu aplikacja wznawia sesję agenta przez `session/load`,
więc agent pamięta wcześniejsze tury; gdy agent tego nie potrafi, UI mówi, że zaczyna
od zera. Panel plików (przycisk w nagłówku, Ctrl+Shift+E / ⌘⇧E) pokazuje folder rozmowy
jako drzewo z gałęzią i oznaczeniami Git oraz edytor plików tekstowych (zapis: Ctrl+S / ⌘S).
Odświeża się po każdej turze i po narzędziu, które mogło coś zapisać. Jeśli plik z
niezapisanym tekstem zmieni się na dysku, panel pokazuje konflikt i niczego nie nadpisuje.

### Wybór modelu przed pierwszą wiadomością

Kliknij **Claude** lub logo i nazwę wybranego modelu pod polem wiadomości.
W jednym menu wybierz najpierw **Claude**, **Codex** albo **Kilo Code**,
a potem model z listy pobranej przez ACP. Kliknięcie modelu zamyka menu.
Przycisk pokazuje nazwę modelu i logo jego producenta, np. DeepSeek V3 przez Kilo Code.
Zamknięcie menu bez wyboru zachowuje dotychczasowe ustawienia i szkic.

Między turami możesz zmienić model w ramach jednego dostawcy. Jeśli wybierzesz
model innego dostawcy, aplikacja przeniesie szkic do nowej rozmowy w tym samym
projekcie. Historia pozostanie w poprzedniej rozmowie.
Ostatni wybór jest zapisywany w SQLite także przed wysłaniem pierwszej wiadomości.
Nowe rozmowy korzystają z niego również po ponownym uruchomieniu aplikacji.

Przy długich listach pojawia się wyszukiwarka. Obok modelu można wybrać
dostępny poziom rozumowania i tryb agenta
(np. Manual / Accept edits / Auto w Claude, Read-only / Full access w Codex,
code / ask / plan w Kilo). Listy, nazwy i opisy pochodzą od agenta.
Dostępne poziomy rozumowania zależą od modelu. Próby na macOS i Linuksie pozostają otwarte.

### Uruchomienie

Nowe wersje testowe dla Windows i macOS znajdziesz w
[Releases](https://github.com/whoyoux/better-code-rust/releases).
Od `v0.2.0` paczki zawierają ekran Dostawcy, wybór modelu i podpisaną, notaryzowaną
aplikację dla macOS, a `v0.2.1` dodaje narzędzia w rozmowie, menu i skróty macOS
oraz zapamiętywanie motywu. Zmiany od `v0.5.0` opisują pliki w [docs/wydania](docs/wydania). Na Windows aplikacja
po instalacji raz pyta o skrót na pulpicie; opcja jest też w Ustawienia → Ogólne. Instrukcja jest w `README.txt`, a suma kontrolna w osobnym pliku `.sha256`.

Interfejs używa tych samych czcionek co T3 Code: na macOS systemowej (SF), na Windows
i Linuksie dołączonego Intera (SIL OFL, [`crates/bc-ui/fonts`](crates/bc-ui/fonts/OFL.txt)).
Kod: pierwsza zainstalowana z SF Mono, Menlo, Consolas, Liberation Mono.

Przy pierwszym starcie wybierz dostawcę nad polem wiadomości. Sprawdź listę plików
i warunki, potwierdź pobranie i zaloguj się w narzędziu dostawcy. Jeśli otworzy się
terminal, polecenie uruchomi się samo po potwierdzeniu. Wróć do aplikacji i kliknij
**Napisz wiadomość**. Możesz też przejść do **Ustawienia → Dostawcy** (przycisk na dole paska
bocznego, Ctrl+, / ⌘,). Na macOS i Windows Claude i Kilo Code nie potrzebują niczego
więcej: aplikacja pobiera oficjalne programy z wydań ich twórców. Codex działa na
Node.js 22+ z npm, który instalujesz samodzielnie z [nodejs.org](https://nodejs.org/en/download);
aplikacja otwiera tę stronę i sama zauważa instalację. Na Linuksie Node.js wymagają wszyscy trzej.

Przed pobraniem ekran pokazuje wersję, wydawcę, rozmiar, folder docelowy, adres i sumę
kontrolną każdego pliku oraz warunki dostawcy, a przy npm także dokładne polecenie.
Nic nie pobiera się przed potwierdzeniem. Wersje i sumy są zapisane w kodzie, a pobrany plik
jest sprawdzany przed rozpakowaniem. Przerwane pobieranie można wznowić. Pobieranie nie
obsługuje serwera proxy.

Każdy dostawca ma własny folder `agents/v2/<claude|codex|kilo>` w katalogu danych użytkownika.
Wcześniejsze instalacje przez npm, także wspólna w `agents/v1`, nadal działają. W tym samym
miejscu sprawdzisz stan (wersja, logowanie, przy npm także Node.js), zalogujesz się
narzędziem dostawcy i wyłączysz dostawcę, którego nie używasz.

Agenci korzystają z własnego logowania (Claude Code, konto Codex/ChatGPT, `kilo auth login`).
Logowanie w terminalu pokazuje polecenie, zanim otworzy okno. Better Code nie odczytuje
plików logowania dostawców.

W **Ustawieniach → Dostawcy** możesz zapisać własny klucz API w systemowym
magazynie kluczy. Zmiana dotyczy nowych połączeń. W Kilo Code użyj klucza
Kilo Gateway. Zapisane logowanie CLI ma pierwszeństwo. Gdy klucz jest zapisany,
adapter Kilo pomija konfigurację projektu.

Better Code nie jest powiązany z Anthropic, OpenAI ani Kilo Code. Prompty trafiają
bezpośrednio do wybranego dostawcy na jego warunkach.

Z kodu źródłowego uruchom aplikację poleceniem `cargo run -p bc-app`.
Do instalacji bez okna użyj `cargo xtask install-agents` dla wszystkich adapterów
lub podaj ich nazwy, np. `cargo xtask install-agents claude kilo`. Instalator pomija
zgodne instalacje. Przy innym pliku blokady odmawia nadpisania katalogu.
`BETTER_CODE_AGENTS_DIR` wskazuje inny katalog adapterów, np. do próbnej instalacji.
Próba bez kosztów (tylko połączenie): `cargo run -p bc-app --example acp_probe -- all`.
Stan dostawców (Node.js, wersja adaptera, zalogowanie, ogłaszane metody logowania),
bez logowania i bez promptu: `--providers`, z próbnym otwarciem sesji: `--providers-deep`.
Instalacja do `BETTER_CODE_AGENTS_DIR` (zmienna wymagana): `--install`.
Całość bez Node.js, z atrapą w miejscu Kilo Code: `cargo build -p bc-app --examples`,
potem `bash scripts/tests/without-node.sh`.
Pierwszy start na czystym profilu (macOS i Windows, kompilacja debug z `bc-ui/visual-test`):
`node scripts/tests/first-start.cjs target/debug/better-code` (na Windows z końcówką `.exe`).
Pełna tura i Stop: dodaj `--live`. Zgoda na narzędzie (odczyt README spoza katalogu
sesji, sonda wybiera pierwszą opcję „zezwól”): `--permission`. Wznowienie sesji
i pamięć poprzedniej tury: `--resume`. Model, rozumowanie i tryb (listy, przełączenie
tam i z powrotem, nowa sesja z innymi ustawieniami, bez promptu): `--settings`.
Jedna prawdziwa tura wybranym modelem i pomiary zużycia, w wydzielonych katalogach:
`--usage-live <model> [rozumowanie] [resume]`. Może kosztować.
Domyślny model nowych rozmów ustawisz zmiennymi `BETTER_CODE_CLAUDE_MODEL`,
`BETTER_CODE_CODEX_MODEL`, `BETTER_CODE_KILO_MODEL`.

Historia jest w `state.db` w katalogu danych: `%LOCALAPPDATA%\BetterCode\data` (Windows),
`~/Library/Application Support/BetterCode/data` (macOS), `$XDG_DATA_HOME/better-code` (Linux).
Katalogi rozmów bez projektu są w `scratch/` obok bazy.
Logi aplikacji otwiera przycisk w Ustawienia → Ogólne. Leżą w `%LOCALAPPDATA%\BetterCode\state\logs`
(Windows), `~/Library/Application Support/BetterCode/state/logs` (macOS) i
`$XDG_STATE_HOME/better-code/logs` (Linux), a z `BETTER_CODE_DATA_DIR` w `logs/` tego katalogu:
najwyżej 5 plików po 1 MiB, czas w UTC. Zawierają zdarzenia, identyfikatory i klasy błędów,
bez treści rozmów, ścieżek i kluczy. Nowe pole trzeba dopisać do listy `FIELDS`
w [logs.rs](crates/bc-app/src/logs.rs), inaczej nie trafi do pliku.
`BETTER_CODE_DATA_DIR` wskazuje inny katalog, np. czysty profil do prób; sonda zapisuje
do bazy tylko wtedy, gdy ta zmienna jest ustawiona.

## Sprawdzenie

Wystarczy stabilny Rust z Cargo obsługującym edycję 2024, komponentami
`rustfmt` i `clippy` oraz natywnym linkerem. Polecenia działają w katalogu głównym.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --locked
cargo test --locked -p bc-app --example install_agents
cargo xtask test-release
cargo build --locked -p bc-app --features bc-ui/visual-test --bin better-code --example acp_probe
```

[Konfiguracja GitHub Actions](.github/workflows/ci.yml) przewiduje te kontrole
na Windows i macOS. W obu workflowach zaznaczenie `linux_only` przy ręcznym uruchomieniu wybiera tylko Linux. Testy rdzenia działają bez kont i sieci.
Testy na pulpicie i z agentami mają osobne kryteria odbioru.

## Budowanie w trybie release

Linux pozostaje dostępny do lokalnego budowania. AppImage v0.5.0 przy poprawnym manifeście bez swojego kanału pozostaje na obecnej wersji. Ustawienia pokażą „Masz najnowszą wersję.”, bez pobierania paczki.

Na wszystkich trzech systemach korzystamy z [narzędzia xtask](xtask/src/main.rs)
w Rust. Uruchom polecenia z katalogu repozytorium. Python nie jest potrzebny.

```sh
cargo xtask test-release
cargo xtask release
```

Polecenie `release` uruchamia testy i kompilację całego workspace z `--release --locked`
dla architektury lokalnego kompilatora. W katalogu `dist/` zapisuje archiwum
oraz plik `.sha256`. Nazwa zawiera wersję pakietu i docelową platformę Rust.

Archiwum zawiera program z `bc-app` i instrukcję. Adaptery instaluje się z Ustawień.

Aby zbudować także paczki do automatycznych aktualizacji, zainstaluj narzędzie
.NET `dotnet tool install --global vpk --version 1.2.161` i uruchom
`cargo xtask release --velopack`. Program `vpk` musi być w `PATH` lub pod
ścieżką wskazaną przez `VPK`. Jeśli .NET jest poza domyślnym katalogiem,
ustaw `DOTNET_ROOT`. Na Linuksie potrzebny jest też `mksquashfs`
z pakietu `squashfs-tools`.

| Platforma | Zwykłe archiwum | Instalacja z aktualizacjami w kompilacji `--velopack` |
|---|---|---|
| Windows x64 | ZIP z `better-code.exe` | Uruchom `*-Setup.exe`. |
| macOS arm64 | ZIP z `Better Code.app` i `MACOS.txt` | Rozpakuj ZIP i przenieś aplikację z `UpdateMac` do zapisywalnego folderu Aplikacje. |
| Linux x64 | tar.gz z `better-code` | Zapisz `.AppImage` w swoim katalogu, nadaj mu prawo wykonania (`chmod +x`) i uruchom. |

Każdy kanał Velopack ma osobny indeks `releases.<platforma>.json` i pełną
paczkę `*-full.nupkg`. Po zbudowaniu można sprawdzić podmianę bez kont
dostawców poleceniem `bash scripts/tests/velopack-macos.sh` na Macu lub
`bash scripts/tests/velopack-linux.sh` na Linuksie. W `dist/` pozostaw zestaw
dla jednej wersji. [Zakres prób](docs/testy/dsk-03g.md).

Pełną próbę na Linuksie (aktualizacja i powrót dwóch wersji w zamontowanym
AppImage) uruchamia ręczny workflow
[Linux update trial](.github/workflows/linux-update.yml). Lokalnie służą do tego
`scripts/tests/appimage-build.sh KATALOG` i
`scripts/tests/appimage-desktop.sh KATALOG WYNIKI`. [Opis próby](docs/testy/dsk-03i.md).

Kolejkę wiadomości w prawdziwym oknie sprawdza
`node scripts/tests/queue-desktop.cjs target/debug/better-code WYNIKI`,
a na Windows i Linuksie ręczny workflow
[Queue trial](.github/workflows/queue-trial.yml). [Opis próby](docs/testy/cmp-07b.md).

Windows i Linux nie mają jeszcze podpisu wydawcy.

**Podpis macOS.** W CI [moduł podpisywania](xtask/src/macos.rs) importuje
certyfikat Developer ID Application do tymczasowego pęku kluczy na runnerze, podpisuje
najpierw `UpdateMac`, potem aplikację z hardened runtime. Po notaryzacji dołącza
bilet Apple, uaktualnia paczkę i indeks, a następnie sprawdza podpis,
`stapler validate` oraz Gatekeepera (`spctl`) na kopiach z końcowego ZIP-a i z paczki aktualizacji.
Tag wymaga notaryzacji. Ręczne uruchomienie na `main` pozwala wybrać `adhoc`,
`developer-id` albo `notarized`. Sekrety repozytorium: `CSC_LINK` (P12 w base64),
`CSC_KEY_PASSWORD`, `APPLE_API_KEY_P8`, `APPLE_API_KEY_ID`, `APPLE_API_ISSUER`.
Lokalnie na Macu `cargo xtask release` stosuje podpis ad hoc. Polecenie
`cargo xtask release --macos-sign` korzysta z Developer ID z pęku kluczy.
Do notaryzacji użyj `cargo xtask release --notary-profile NAZWA_PROFILU`.
W CI przygotowanie aplikacji i podpis to osobne kroki. Wyłącznie gotowy program
`xtask sign-macos` otrzymuje sekrety w kroku podpisywania.

### GitHub Actions

[Release builds](.github/workflows/release.yml) uruchamia się po wypchnięciu
zmian do `main`, dla tagów `v*`, ręcznie przez **Run workflow** oraz w PR
zmieniających narzędzie wydaniowe lub jego workflow. W [historii uruchomień](https://github.com/whoyoux/better-code-rust/actions/workflows/release.yml)
wybierz przebieg i pobierz paczkę z sekcji **Artifacts**. Archiwa z sumami
kontrolnymi pozostają dostępne przez 14 dni.

Tag wymaga obecności `bc-app` i dokładnej zgodności z `v<wersja pakietu>`.
Taką samą kontrolę można wymusić lokalnie opcją `--tag v0.1.0`.
Po poprawnym zbudowaniu paczek macOS i Windows dla tagu zadanie `publish` publikuje
wydanie w GitHub Releases z archiwami i sumami SHA-256. Tag `vX.Y.Z` daje
wydanie stabilne z podpisanym `update-v1.json` (klucz w sekrecie
`BC_UPDATE_SIGNING_KEY`, bez niego publikacja się przerywa). Tylko takie
wydania aplikacja proponuje jako aktualizacje. Tag z przyrostkiem, na przykład
`v0.3.0-rc.1`, daje wersję testową (pre-release) bez manifestu.

**Aktualizacje.** Od `v0.3.1` automatyczną podmianę obsługują instalacja przez
Setup.exe, aplikacja macOS i AppImage. Wydanie `v0.3.0` obsługuje ją tylko po
instalacji przez Setup.exe, więc na macOS i Linuksie `v0.3.1` trzeba zainstalować
ręcznie. Paczki testowe z Actions nie są źródłem aktualizacji.

W Ustawieniach → Aktualizacje można zmienić domyślny tryb automatyczny.
Przed instalacją Better Code sprawdza podpis Ed25519 manifestu, indeks, wersję
i SHA-256 paczki oraz zachowuje podpisaną paczkę bieżącej wersji do odzyskiwania.
Po zamknięciu sesji i SQLite instalator czeka na zakończenie procesu. Restart
wymaga wybrania go w aplikacji. Po dwóch nieudanych startach nowej wersji
kolejny start może przywrócić poprzednią wersję z lokalnej kopii.

Testy `cargo xtask test-release` korzystają z tymczasowych projektów Cargo.
Sprawdzają m.in. uruchomienie programu po rozpakowaniu, sumę kontrolną,
odrzucenie niewłaściwego tagu i przerwanie wydania po błędzie testów.

## Pierwsza weryfikacja rdzenia

12 grudnia 2026 r. na Windows x86_64 przeszło pięć testów jednostkowych,
formatowanie, Clippy i kompilacja. Z tego samego komputera sprawdzono też
kompilację biblioteki i poprawność typów testów dla `aarch64-apple-darwin`
oraz `x86_64-unknown-linux-gnu` przy użyciu Rust 1.100.1.
[Pierwszy przebieg GitHub Actions](https://github.com/whoyoux/better-code-rust/actions/runs/49000399544)
potwierdził też przejście testów rdzenia na Windows, macOS i Ubuntu.
