# better-code-rust

Projekt lokalnej aplikacji desktopowej w Rust i GPUI na Windows, macOS i Linux.
Pierwsze wydanie ma obsłużyć Claude Code, Codex i Kilo Code przez ACP oraz
motywy z podglądem na żywo.

**[Plan architektury i katalog funkcji](docs/T3-FUNKCJE-I-ARCHITEKTURA-RUST.md)**

- [Podział pakietów i przepływ danych](docs/T3-FUNKCJE-I-ARCHITEKTURA-RUST.md#architektura)
- [Integracja ACP](docs/T3-FUNKCJE-I-ARCHITEKTURA-RUST.md#acp) i [motywy](docs/T3-FUNKCJE-I-ARCHITEKTURA-RUST.md#motywy)
- [Różnice między systemami](docs/T3-FUNKCJE-I-ARCHITEKTURA-RUST.md#platformy)
- [Etapy](docs/T3-FUNKCJE-I-ARCHITEKTURA-RUST.md#plan) i [warunki odbioru](docs/T3-FUNKCJE-I-ARCHITEKTURA-RUST.md#testy)

## Stan projektu

Początek M0a. Workspace Cargo zawiera [bc-core](crates/bc-core/src/run.rs),
pierwsze reguły cyklu tury agenta. Rdzeń rozróżnia żądanie zatrzymania,
potwierdzony wynik i utratę procesu. Ignoruje spóźnione zdarzenia innych tur.

Projekt nie ma jeszcze pliku wykonywalnego, GUI, SQLite ani połączeń z agentami.
Działający prototyp z symulowanym czatem pozostaje w osobnym repozytorium
`better-code-rust-poc`. Kolejny krok M0a to uruchomienie minimalnego okna
bez WebView i test rzeczywistych sesji na trzech systemach.

## Sprawdzenie

Wystarczy stabilny Rust z Cargo obsługującym edycję 2024, komponentami
`rustfmt` i `clippy` oraz natywnym linkerem. Polecenia działają w katalogu głównym.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo build --workspace --locked
cargo test --workspace --locked
```

[Konfiguracja GitHub Actions](.github/workflows/ci.yml) przewiduje te kontrole
na Windows, macOS i Ubuntu. Testy rdzenia działają bez kont i sieci.
Testy na pulpicie i z agentami mają osobne kryteria odbioru.

## Budowanie w trybie release

[Skrypt wydaniowy](scripts/release.py) wymaga Pythona 3.11 lub nowszego.
Korzysta wyłącznie z biblioteki standardowej Pythona i lokalnego toolchainu Rust.

**Windows (PowerShell)**

```powershell
py -3 scripts/release.py
```

**macOS i Linux**

```sh
python3 scripts/release.py
```

Skrypt uruchamia testy i kompilację całego workspace z `--release --locked`
dla architektury lokalnego kompilatora. W katalogu `dist/` zapisuje archiwum
oraz plik `.sha256`. Nazwa zawiera wersję pakietu i docelową platformę Rust.

**Na obecnym etapie** paczka `bc-core` zawiera bibliotekę `.rlib` i informacje
o wersji kompilatora. Do uruchomienia aplikacji potrzebny będzie pakiet `bc-app`.
Gdy dołączy do workspace, skrypt automatycznie wybierze jego program
wykonywalny. Przy kilku programach ustaw `package.default-run` w manifeście
`bc-app`.

| Platforma | Przyszła paczka aplikacji |
|---|---|
| Windows x64 | ZIP z `better-code.exe` |
| macOS arm64 | tar.gz z `Better Code.app` |
| Linux x64 | tar.gz z `better-code` |

Paczki służą do testowania. Skrypt nie podpisuje aplikacji, nie wykonuje
notaryzacji i nie dołącza zewnętrznych bibliotek ani zasobów.

### GitHub Actions

[Release builds](.github/workflows/release.yml) uruchamia się po wypchnięciu
zmian do `main`, dla tagów `v*`, ręcznie przez **Run workflow** oraz w PR
zmieniających skrypty wydaniowe lub ich workflow. W [historii uruchomień](https://github.com/whoyoux/better-code-rust/actions/workflows/release.yml)
wybierz przebieg i pobierz paczkę z sekcji **Artifacts**. Archiwa z sumami
kontrolnymi pozostają dostępne przez 14 dni.

Tag wymaga obecności `bc-app` i dokładnej zgodności z `v<wersja pakietu>`.
Taką samą kontrolę można wymusić lokalnie opcją `--tag v0.1.0`.
Workflow nie tworzy tagów ani publicznych wydań w GitHub Releases.

Testy pakowania uruchomisz poleceniem `python3 scripts/test_release.py -v`
lub `py -3 scripts/test_release.py -v` na Windows. Korzystają z tymczasowych
projektów Cargo i sprawdzają m.in. uruchomienie programu po rozpakowaniu.

## Pierwsza weryfikacja rdzenia

12 grudnia 2026 r. na Windows x86_64 przeszło pięć testów jednostkowych,
formatowanie, Clippy i kompilacja. Z tego samego komputera sprawdzono też
kompilację biblioteki i poprawność typów testów dla `aarch64-apple-darwin`
oraz `x86_64-unknown-linux-gnu` przy użyciu Rust 1.100.1.
[Pierwszy przebieg GitHub Actions](https://github.com/whoyoux/better-code-rust/actions/runs/49000399544)
potwierdził też przejście testów rdzenia na Windows, macOS i Ubuntu.
