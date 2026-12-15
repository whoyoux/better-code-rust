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

- Koszty zapisujemy w milionowych częściach jednostki. Nowa sesja zaczyna od zera. Wznowiona korzysta z ostatniego zapisanego pomiaru. Licznik Claude może po wznowieniu zacząć od zera, opis w próbie USG-05b. Spadek licznika, zmiana waluty albo brak punktu odniesienia pozostawiają koszt tury nieznany. Suma obejmuje zgłoszone koszty tur, osobno dla każdej waluty.
- Zachowujemy tylko liczbowe pomiary, jednostkę, długość okna i czas resetu. Opisy, nazwy planów, identyfikatory pul i liczników, odnośniki oraz `_meta` są odrzucane. Reset wyświetlamy z podaną strefą czasową.
- Pusta lista pomiarów czyści poprzedni stan dostawcy. Błąd lub przekroczenie 8 sekund pozostawia ostatni znany stan. Brak danych nie wprowadza zer do historii.

## Prawdziwe konta (USG-05b), 15 grudnia 2026 r.

MacBook Air M1, macOS 27.2, Node.js 26.15.0, kod `21c5a6d` z sondą `--usage-live`. Wydzielone `BETTER_CODE_DATA_DIR` i `BETTER_CODE_AGENTS_DIR`, puste foldery projektów, istniejące logowanie w oficjalnych narzędziach. Prowadził Claude Opus 5.5 za zgodą właściciela. Pośrednik na stdio zapisywał z ACP tylko liczby zużycia, kody błędów i identyfikatory modeli. Nie czytano tokenów ani plików logowania.

```sh
acp_probe "Claude Code" --usage-live haiku low          # druga tura: dopisać resume
acp_probe "Codex" --usage-live gpt-5.6-luna low
acp_probe "Kilo Code" --usage-live kilo/upstage/solar-mini-4-5-free low
```

| | Claude, 0.117.1 | Codex, 2.14.1 | Kilo Code, 7.8.32 |
|---|---|---|---|
| Model, rozumowanie | Haiku 5.5, low | GPT-5.6 Luna, low | Solar Mini 4.5 (free), low |
| Tury | 2, druga po wznowieniu | 1, odrzucona przez limit | 1 |
| Koszt z adaptera | 0,0087642 USD, potem 0,0051787 USD | brak | 0 USD |
| Koszt w Better Code | 0,008764 USD, potem brak (błąd niżej) | brak | 0 USD |
| Tokeny razem | 43 816 i 43 870 | brak | 16 841 |
| Składniki tokenów | wejście, wyjście, odczyt i zapis cache | brak | wejście, wyjście, rozumowanie |
| Kontekst | 43 816, potem 43 870 z 1 mln | brak | 16 838 z 524 288 |
| Limity | okna 5 godzin i 7 dni | okna 5 godzin i 7 dni | adapter nie ogłasza `quota` |
| Limity po turze | nowa odpowiedź po każdej turze, po drugiej wzrost o 0,1 p.p. | nowa odpowiedź po błędzie | nie dotyczy |

Tokeny, kontekst, procenty i czasy resetu w zdarzeniach silnika są równe danym z adaptera. Koszt jest zaokrąglony do milionowych części. Baza zapisała te same liczby. Zrzuty okna rozmowy z tej bazy pokazują koszt i tokeny pod odpowiedzią, a przy polu wiadomości kontekst, sumę kosztów i najbardziej wykorzystany limit. Przy Codex i Kilo brakujące dane nie są pokazane jako zero.

**Limit Codex.** Adapter odrzucił turę kodem -32003. W rozmowie widać komunikat dostawcy z terminem odnowienia, informację „Agent przerwał odpowiedź lub osiągnął limit.” i „7 dni · 100%”. Komunikat nie jest powtórzony, sesja pozostała otwarta, tura ma stan `failed` bez kosztu i tokenów.

**Znaleziony błąd: koszt Claude po wznowieniu.** SDK kontynuuje sumę wznowionej sesji tylko wtedy, gdy poprzedni proces zapisał ją w transkrypcie. W próbie zapisu nie było i licznik zaczął od zera. Better Code odejmował wcześniejszy pomiar, więc koszt tury przepadł. Przy droższej turze byłby zaniżony. Po poprawce:

- Pierwszy odczyt niższy od zapisanego oznacza licznik od zera i jest kosztem tej tury.
- Odczyt równy lub wyższy może obejmować starsze tury. Koszt tej jednej tury pozostaje nieznany, kolejne są liczone normalnie.
- Codex i Kilo działają jak wcześniej. Kilo po wczytaniu sesji nie przysyła kosztu.

Poprawkę sprawdzają testy z odczytami z próby (silnik i atrapa ACP). Nie powtarzano jej na koncie.

### Ograniczenia próby na kontach

- Koszt Claude to szacunek SDK według cennika, nie rachunek. Podczas próby interfejs pokazywał go także na subskrypcji. Od USG-06 koszt jest ukryty, gdy konto ma okna limitów. Baza nadal go zapisuje.
- Limit Claude zużywały równolegle inne sesje. Wzrost potwierdza odświeżenie, nie zużycie samej tury.
- Otwarte: udana tura Codex po odnowieniu limitu, koszt płatnego modelu Kilo i ciągłość jego licznika po wznowieniu.
- Tury wysłała sonda przez ten sam silnik, zrzuty pokazują zapisaną historię. Nie sprawdzono aktualizacji okna w trakcie tury ani prawdziwych kont na Windows i Linuksie.
