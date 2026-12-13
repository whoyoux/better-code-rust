# M0a i M0b na MacBooku Air · 13 grudnia 2026

Próba na urządzeniu dotyczy rewizji `6c74178`. MacBookAir10,1 z Apple M1, macOS 27.2.1 (26B131), GPUI i Metal. Użyto Rust 1.100.1, Node 26.15.0 oraz kompilacji debug z `bc-ui/visual-test`. Biblioteka ACP 5.9.0. Uruchomienie przez `env -i` z oddzielnymi `HOME`, `BETTER_CODE_DATA_DIR`, `BETTER_CODE_AGENTS_DIR`, `CLAUDE_CONFIG_DIR` i `CODEX_HOME`.

## Okno i adaptery

Zainstalowano trzy przypięte adaptery w pustym katalogu. Kontrola stanu każdego zwróciła `NotSignedIn`. Test sterował metodami aplikacji. Nie sprawdzał fizycznych kliknięć ani klawiatury.

| Adapter | Katalog i wybór | Restart |
|---|---|---|
| Claude 0.117.1 | 5 modeli, wybrano `sonnet` | Sonnet 5.5 widoczny w oknie i SQLite |
| Kilo 7.8.32 | 413 modeli, wyszukano DeepSeek i wybrano `kilo/deepseek/deepseek-chat` | DeepSeek V3 w oknie i SQLite |
| Codex 2.14.1 | `Authentication required` przy pustym profilu | Nie sprawdzono |

Anulowanie wyboru w Kilo zachowało szkic i model. Po przejściu z Claude do Kilo zachowano szkic i dotychczasową rozmowę testową w pamięci. SQLite ze schematem 7 nie zawierał wątków. Zaobserwowano, że napis „Połączono” może sugerować zalogowanie, choć potwierdza tylko połączenie z adapterem.

## Odpowiedź, Stop i wznowienie

`cargo test --workspace --locked` zakończyło się wynikiem 91/91, w tym 34 testy `bc-agent`. Atrapa ACP potwierdziła zapis tekstu i obsługę zgód, Stop przed połączeniem i w trakcie zgody, stan przerwania po utracie procesu, `session/load` bez ponownego dopisywania historii i obsługę braku wznowienia. Po otwarciu bazy niedokończone tury oznaczono jako przerwane.

Nie wysyłano promptów do dostawców. Do sprawdzenia na koncie testowym pozostają prawdziwa odpowiedź, Stop i wznowienie oraz zamknięcie okna w trakcie zgody i odtworzenie rozmowy w GUI. Nie testowano paczki dystrybucyjnej ani Terminal.app. Lokalny zestaw narzędzi na MacBooku nie zawierał rustfmt i Clippy. Ich wyniki w CI dotyczą osobnych maszyn.
