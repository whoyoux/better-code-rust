# Proces pracy agentów

Ten dokument opisuje, jak agent (Claude Code, Codex, Kilo Code lub inny) prowadzi prace nad Better Code Rust. Wystarczy samo repozytorium. Cały stan, który potrzebny jest następnej osobie lub następnemu agentowi, trafia do repozytorium, a nie zostaje w rozmowie.

## Role

- **Koordynator.** Agent, z którym rozmawia właściciel projektu. Wybiera zadania, rozdziela je między subagentów, sprawdza i scala wyniki, zapisuje stan prac i wypycha zmiany. Sam pisze tylko małe poprawki, integrację we wspólnych plikach i dokumentację.
- **Subagent.** Wykonuje jedno zadanie w wyznaczonym zakresie plików. Nie uruchamia własnych subagentów, nie zmienia wspólnych plików bez zgody koordynatora i kończy pracę raportem.
- **Właściciel projektu.** Podejmuje decyzje produktowe, prawne i dotyczące kont. Agent pyta go tylko o to, czego nie da się rozstrzygnąć z kodu, planu i stanu prac.

Właściciel pisze po polsku i odpowiedzi do niego są po polsku. Dokumentacja w `docs/` jest po polsku, kod, komentarze i komunikaty commitów po angielsku.

## Cykl pracy

### 1. Rozpoznanie

1. `git pull`, potem `git status` i `git log --oneline -10`. Niezacommitowane zmiany po poprzedniej sesji to praca do dokończenia, nie śmieci. Ustal, do którego zadania należą (wiersze „W toku” w stanie prac), sprawdź je i scal albo opisz.
2. Przeczytaj [stan prac](STAN-PRAC.md), a dla wybranego zadania odpowiedni rozdział [planu](T3-FUNKCJE-I-ARCHITEKTURA-RUST.md).
3. Sprawdź wynik CI na `main` (`gh run list --limit 4`). Czerwone CI naprawiasz przed nową pracą.

### 2. Wybór i oznaczenie zadań

1. Zadania bierz z tabel „Wolne” w stanie prac albo z polecenia właściciela. Brakujące zadanie najpierw dopisz do tabeli: zakres, warunek odbioru, stan.
2. Zadania równoległe muszą mieć rozłączne pliki. Wspólne punkty integracji (`Cargo.toml`, `Cargo.lock`, `crates/bc-engine/src/lib.rs`, `crates/bc-app/src/main.rs`, `crates/bc-ui/src/{lib,view}.rs`, workflowy CI) zmienia tylko koordynator.
3. Przed startem oznacz w tabeli stan „W toku” i właściciela w postaci `model / zakres · gałąź`, na przykład `Sonnet / git · main`. Zacommituj i wypchnij to oznaczenie, żeby inni nie wzięli tego samego.

### 3. Delegowanie

Jedno zadanie to jeden subagent. Dobierz model do ryzyka, a nie do rozmiaru:

| Rodzaj pracy | Model i poziom rozumowania |
|---|---|
| Bezpieczeństwo, sekrety, podpisy, kryptografia, logowanie dostawców, wydania | Najmocniejszy dostępny model (np. Claude Opus, GPT Astra), wysoki |
| Nowy moduł z wieloma przypadkami brzegowymi, równoległość, format danych | Mocny model, wysoki lub średni |
| UI według gotowego API, parser, testy, raporty z prób | Średni model (np. Claude Sonnet, GPT Sol), średni |
| Wyszukiwanie w kodzie, proste zmiany mechaniczne | Najszybszy model, niski |

Mieszaj dostawców, gdy jeden ma limit. Jeśli subagent padnie na limicie, uruchom to samo zadanie na modelu innego dostawcy i zapisz to w raporcie.

Każde zlecenie zawiera:

```text
Zadanie: <identyfikator z planu> · <nazwa>
Repo: <ścieżka>, gałąź main, rewizja <sha>
Przeczytaj: AGENTS.md, docs/PROCES-PRACY.md, docs/STAN-PRAC.md, plan §<rozdział>
Cel: <co ma działać>
Zakres plików: <wolno zmieniać>
Nie zmieniaj: wspólnych plików integracji; zgłoś potrzebne zmiany w raporcie
Warunek odbioru: <z tabeli w STAN-PRAC>
Sprawdź: cargo fmt, clippy z -D warnings i testy swojego pakietu
Zasady: bez prawdziwych kont i kluczy, wydzielony BETTER_CODE_DATA_DIR, żadnych poświadczeń w kodzie, logach i argumentach poleceń
Nie commituj i nie wypychaj (chyba że zlecenie mówi inaczej)
Raport: zmienione pliki, publiczne API, wyniki testów, czego nie sprawdzono, potrzebne zmiany we wspólnych plikach
```

Pierwszym celem jest macOS, drugim Windows. Prób na Linuksie na razie nie zlecamy. Testy na innym urządzeniu zleca się subagentowi uruchomionemu na tym urządzeniu. Wynik trafia do raportu w `docs/testy/`.

**Gdzie kompilować.** Właściciel pracuje na swoim PC z Windows, więc kompilacja i testy nie mogą go spowalniać. Subagentów i pełne sprawdzenie uruchamiaj na MacBooku: środowisko T3 „MacBook Air (Kamil)”, repozytorium `/Users/whx/.t3/projects/better-code-rust`. Pomiar z 13 grudnia 2026 r. na M1: przebudowa pakietów projektu po zmianie trwa 3 s, Clippy 18 s, a wszystkie testy 9 s. Integrację z PC sprawdzaj po wypchnięciu na tymczasową gałąź `integracja/<zadania>`. Gałąź usuń po scaleniu z `main`. Na Windows kompiluj tylko, gdy zadanie wymaga tego systemu (np. próba instalatora), z mniejszą liczbą wątków (`CARGO_BUILD_JOBS`). Wynik na Windows sprawdza też CI.

### 4. Integracja i sprawdzenie

1. Po każdym zakończonym subagencie przejrzyj diff. Kod dotyczący sekretów, logowania, podpisów, instalacji i sieci czytasz w całości.
2. Dopisz zmiany we wspólnych plikach i uruchom pełne sprawdzenie:

   ```sh
   cargo fmt --all -- --check
   cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
   cargo test --workspace --locked
   cargo test --locked -p bc-app --example install_agents
   cargo xtask test-release
   cargo build --locked -p bc-app --features bc-ui/visual-test --bin better-code --example acp_probe
   ```

3. Zmiany w UI sprawdź zrzutem z testu wizualnego (zmienne `BC_UI_*`, opis w README i w `crates/bc-ui/src/visual.rs`) i obejrzyj go.
4. **Commituj każde zadanie od razu po jego sprawdzeniu**, nie wszystkie razem na końcu. Sesja może się skończyć w dowolnej chwili przez limit konta, a niezacommitowane zmiany kilku zadań trudno potem rozdzielić.

### 5. Zapis stanu

Stan prac jest jedynym źródłem prawdy o tym, co zrobiono. Po każdym zadaniu:

- W wierszu zadania zmień stan na `Gotowe \`<sha>\`` z odnośnikiem do kodu i jednym zdaniem o tym, czego jeszcze brakuje.
- Zapisz, co sprawdzono i gdzie: testy jednostkowe, CI, urządzenie. Nie myl kompilacji w CI z próbą na urządzeniu.
- Raport z próby systemowej zapisz w `docs/testy/<system>.md`: rewizja, OS, CPU, backend, profil ACP, wyniki, czego nie sprawdzono. Bez treści rozmów i poświadczeń.
- Decyzje właściciela zapisz z datą na początku stanu prac.
- Dopisz kolejne wolne zadania, które wynikły z pracy, z zakresem i warunkiem odbioru.

Jeśli kończysz sesję w trakcie pracy, zostaw wiersz „W toku” z notatką: co jest gotowe, co niezacommitowane, co dalej.

### 6. Wypchnięcie

1. Opisowe commity po angielsku, w trybie rozkazującym, jeden zakres na commit. Stopkę współautorstwa dodaj zgodnie z ustawieniami swojego narzędzia.
2. Wypychaj na `main` (taka jest zgoda właściciela dla tego repozytorium), chyba że właściciel poprosi o gałąź lub PR.
3. Poczekaj na CI (`Rust` i `Release builds`). Czerwony macOS lub Windows naprawiasz od razu. Linux uruchamia się wyłącznie ręcznie (`linux_only`). Zadanie publikacji na Ubuntu sprawdza paczki macOS i Windows.

### 7. Raport dla właściciela

Krótko, po polsku: co działa (z rewizją), który model co zrobił, co sprawdzono i na czym, czego nie sprawdzono, decyzje do podjęcia, następne wolne zadania. Nie zapowiadaj wyników zadań, które jeszcze trwają.

## Zasady, których nie wolno łamać

- Nie łamiemy regulaminów ani polityk prywatności Anthropic, OpenAI i Kilo Code. Zasady dla dostawców opisuje [plan §6.15](T3-FUNKCJE-I-ARCHITEKTURA-RUST.md). Logowanie odbywa się wyłącznie w oficjalnym narzędziu dostawcy, tak jak w T3 Code.
- Nie czytamy, nie kopiujemy, nie przechowujemy i nie pośredniczymy w danych logowania ani tokenach dostawców. Wyjątkiem są klucze API, które użytkownik sam wpisze. Trzymamy je w systemowym magazynie kluczy.
- Sekrety nie trafiają do rozmowy, logów, argumentów poleceń ani repozytorium. Sekrety wydania (podpis Apple) są wyłącznie w sekretach GitHub Actions tego repozytorium.
- Próby z agentami robimy w wydzielonym `BETTER_CODE_DATA_DIR` i `BETTER_CODE_AGENTS_DIR`. Prawdziwych kont używamy tylko za zgodą właściciela.
- W interfejsie dostawca Anthropic nazywa się „Claude”, nie „Claude Code”.
- Działania nieodwracalne lub widoczne na zewnątrz (nowe wydanie, tag, zmiana sekretów, publikacja) wymagają zgody właściciela.
