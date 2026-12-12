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

## Pierwsza weryfikacja rdzenia

12 grudnia 2026 r. na Windows x86_64 przeszło pięć testów jednostkowych,
formatowanie, Clippy i kompilacja. Z tego samego komputera sprawdzono też
kompilację biblioteki i poprawność typów testów dla `aarch64-apple-darwin`
oraz `x86_64-unknown-linux-gnu` przy użyciu Rust 1.100.1.
Testy na macOS i Linuksie pozostają do uruchomienia na tych systemach.
