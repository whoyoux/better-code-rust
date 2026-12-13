# USG-05 · Zużycie w ACP v1

Próba 13 grudnia 2026 r. na Windows 11 Pro x64, Ryzen 7 9800X3D, GPUI/D3D11, Node.js 26.2.0. Baza kodu `b0a1875` ze zmianami USG-05. Biblioteka `agent-client-protocol` 5.9.0, schemat 1.25.0, cechy `unstable_quota` i `unstable_end_turn_token_usage`.

## Co zaobserwowano

Uruchomiłem `acp_probe all --usage` na kopii zainstalowanych pakietów w wydzielonym `BETTER_CODE_AGENTS_DIR`. Proces miał puste katalogi domowe, konfiguracji i danych (również `CLAUDE_CONFIG_DIR`, `CODEX_HOME` i XDG), osobny `BETTER_CODE_DATA_DIR` i środowisko bez kluczy. Ten tryb używa zwykłego uruchomienia adaptera, bez odczytu klucza z magazynu systemowego. Nie logowałem się i nie wysyłałem promptów do dostawców.

| Adapter | Sonda na pustym profilu | Odczyt kodu dystrybucji ACP v1 |
|---|---|---|
| Claude, `claude-agent-acp` 0.117.1 | Ogłoszone `quota`. Otwarcie sesji powiodło się. Odpowiedź `quota/status` bez pomiarów. | `dist/v1/acp-agent.js` przekazuje `usage_update` z `used` i `size`, przy wyniku także narastający koszt w USD, jeśli dostępne jest zużycie. `turnOutcome` zwraca tokeny tury, w tym odczyt i zapis pamięci podręcznej. `dist/quota-status.js` obsługuje odpowiedzi i powiadomienia z oknami m.in. 5 godzin i 7 dni. |
| Codex, `codex-acp` 2.14.1 | Ogłoszone `quota`. Próba otwarcia sesji nie powiodła się, więc bez odpytywania o limity. | `dist/index.js` wysyła `usage_update` z zajętością i rozmiarem okna, bez kosztu. `PromptTokenUsage` i `buildPromptUsage` wyliczają tokeny promptu, gdy są dostępne, także odczyt z pamięci podręcznej i rozumowanie. `quotaStatus` i aktualizacje przekształcają limity w okna z procentami i czasem resetu. |
| Kilo Code, `@kilocode/cli` 7.8.32 | Brak `quota`. Sesja `acp --pure` otwarta. Bez wywołania `quota/status`. | Pakiet uruchamia skompilowany `kilo.exe`. Nie potwierdzono, czy podczas tury raportuje kontekst, koszt i tokeny. |

Puste profile nie potwierdzają zachowania podczas rzeczywistej tury, dostępności danych na konkretnym planie ani ciągłości licznika kosztów u dostawcy po wznowieniu. Nie sprawdzono prawdziwych limitów, macOS ani Linuksa.

## Próba offline i historia

Do powtórzenia na Windows w katalogu repozytorium z Node.js 22+ i Rustem. Sonda wysyła dwie tury wyłącznie wtedy, gdy plik startowy jest identyczny z dołączoną atrapą. Wypisuje rodzaje zdarzeń i obecność pól. Katalog danych zawiera tylko syntetyczną rozmowę.

```powershell
cargo build --locked -p bc-app --features bc-ui/visual-test --bin better-code --example acp_probe
$root = Join-Path (Get-Location) 'target/usg05'
$env:BETTER_CODE_DATA_DIR = Join-Path $root 'mock/bc'
$env:BETTER_CODE_AGENTS_DIR = Join-Path $root 'mock/agents'
$bin = Join-Path $env:BETTER_CODE_AGENTS_DIR 'v2/kilo/node_modules/@kilocode/cli/bin'
New-Item -ItemType Directory -Force -Path $bin, $env:BETTER_CODE_DATA_DIR | Out-Null
Copy-Item scripts/tests/mock-acp.cjs (Join-Path $bin 'kilo')
& target/debug/examples/acp_probe.exe 'Kilo Code' --usage
$env:BC_UI_HISTORY = '1'
$env:BC_UI_USAGE = '1'
$env:BC_UI_CAPTURE = Join-Path $root 'history.png'
& target/debug/better-code.exe
$env:BC_UI_LIGHT = '1'
$env:BC_UI_CAPTURE = Join-Path $root 'history-light.png'
& target/debug/better-code.exe
```

Atrapa ogłosiła `quota`, odpowiedziała na `quota/status` po otwarciu sesji i po obu turach. W każdej turze dotarły kolejno `usage_update` bez kosztu, aktualizacja z kosztem, `quota/status_update` i tokeny w odpowiedzi `session/prompt`. Po ponownym uruchomieniu historia pokazuje po 0,125 USD i 1,5 tys. tokenów na odpowiedź. Przy polu wiadomości widać 53 tys. z 200 tys. tokenów kontekstu, sumę 0,25 USD i najbardziej wykorzystane okno (68% w 5 godzin).

## Interpretacja pomiarów

- Koszty zapisujemy w milionowych częściach jednostki. Nowa sesja zaczyna od zera. Wznowiona korzysta z ostatniego zapisanego pomiaru. Spadek licznika, zmiana waluty albo brak punktu odniesienia pozostawiają koszt tury nieznany. Suma obejmuje zgłoszone koszty tur, osobno dla każdej waluty.
- Zachowujemy tylko liczbowe pomiary, jednostkę, długość okna i czas resetu. Opisy, nazwy planów, identyfikatory pul i liczników, odnośniki oraz `_meta` są odrzucane. Reset wyświetlamy z podaną strefą czasową.
- Pusta lista pomiarów czyści poprzedni stan dostawcy. Błąd lub przekroczenie 8 sekund pozostawia ostatni znany stan. Brak danych nie wprowadza zer do historii.
