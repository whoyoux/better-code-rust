# PNL-12b · symulator iOS w panelu

17 grudnia 2026 r., MacBook Air M1 (16 GB), macOS 27.2.1 arm64, Xcode 27.3 (27C47), symulator iPhone 17 z iOS 27.0. Gałąź na `5995a76`. Bez kont, wydzielone katalogi danych i agentów. Użyto jednego symulatora założonego w PNL-12a. Innych urządzeń ani sesji nie dotykano.

**Wniosek: warunek odbioru spełniony na tym Macu.** Obraz ma 60 klatek na sekundę, pomocnik zużywa 3–7% rdzenia, a ukryty panel 0%. Awaria pomocnika kończy się komunikatem i przyciskiem „Połącz ponownie”. Okno sterowano zdarzeniami wewnątrz aplikacji, więc fizycznej myszy i klawiatury jeszcze nie sprawdzono.

**Tego samego dnia poprawiono uwagi niezależnego przeglądu** na scalonym `38cc228` i powtórzono próbę. Wyniki są w [osobnej części](#poprawki-po-przeglądzie). Panel urządzeń T3 dwa razy zawiódł, więc za zgodą właściciela użyto wprost narzędzi Xcode i programu próbnego.

## Wydajność

Kompilacja wydania, okno 1280 × 820, panel 420 pkt. 100% to jeden rdzeń.

| | Klatki/s | Okno | Pomocnik | Narysowanie całego okna (mediana przebiegu) |
|---|---|---|---|---|
| Pusta rozmowa, okno aktywne, 3 × 10 s | 59,7–60,1 | 9–22% | 3–7% | 0,6–2,4 ms |
| Rozmowa z kartami narzędzi, 10 s | 60,1 | 25% | 6% | 2,9 ms |
| Okno nieaktywne, 2 × 10 s | 33 | 8% | 4% | 0,9–1,2 ms |
| Panel zamknięty, 3 × 10 s | 0 | 1% | **0,0%** | – |
| Panel zamknięty, rozmowa z kartami | 0 | 2% | **0,0%** | – |
| Okno zminimalizowane | 0 | 0,2% | **0,0%** | – |

- **Okno nieaktywne** rysuje ok. 30 klatek, bo tak ogranicza je GPUI. To nie jest strata w przesyłaniu.
- **Między procesami.** Klatka 1206 × 2622 dociera do aplikacji 1,7–2,0 ms po odczycie z symulatora (mediana). W chwili rysowania ma ok. 11 ms, głównie przez czekanie na odświeżenie ekranu.
- **Dotyk.** Od wysłania do zmienionego obrazu w aplikacji mija 18,0–19,0 ms (mediany 3 przebiegów, 80 prób, najgorsza 83 ms). To pomiar bez okna, aplikacją próbną z PNL-12a. Doliczając rysowanie, daje to ok. 28 ms wobec 32,6 ms w PNL-12a. Tej sumy nie zmierzono wprost.
- **Próg 2 ms na klatkę** dotyczył zamiany obrazu w wątku okna. Teraz robi ją pomocnik, a okno tylko wstawia gotowy bufor. Sam koszt wstawienia nie był mierzony osobno. Przy rozmowie z kartami rysowanie całego okna trwa 2,9 ms, bo każda klatka rysuje je od nowa.
- **Nieruchomy ekran:** 0 klatek, pomocnik 0,0% (kompilacja testowa). Ustawienia otwarte nad panelem: tak samo.

## Co sprawdzono w oknie

| Funkcja | Wynik |
|---|---|
| Lista, start, wyłączenie | Działa. Każde wyłączenie wymaga potwierdzenia. |
| Wyłączenie z zewnątrz (`simctl shutdown`) | Panel sam wraca do listy. |
| Kliknięcie, przeciąganie | Działa pionowo i poziomo. Kwadrat idzie za palcem, klawisze ekranowe trafiają we właściwe litery. |
| Przesunięcie od dolnej krawędzi | Otwiera ekran główny. |
| Kółko | Przewija o tyle, o ile przesunięto palec. Poprawione w tej próbie. |
| Klawiatura | `Better-Code(12b)`, strzałka i Backspace. Znaki z Shift poprawne. Bez uprawnienia Dostępność i bez okna Device Hub. |
| Ekran główny, obrót | Działa. Cztery obroty wracają do początku. |
| Zrzut | Poprawny PNG z całym ekranem. Samego schowka nie sprawdzono, żeby nie nadpisać zawartości właściciela. |
| Awaria pomocnika (`SIGKILL`) | Okno działa dalej, komunikat i ponowne połączenie działają. Symulator działa. |
| `SIGKILL` aplikacji | Pomocnik kończy się sam, symulator działa dalej. |
| Brak Xcode | Prawdziwe wykrywanie w piaskownicy, która ukrywa Xcode: instrukcja i przycisk App Store. Także gdy wybrane są same narzędzia wiersza poleceń. |
| Utwardzone środowisko (`codesign -o runtime`) | Pomocnik z podpisem lokalnym ładuje biblioteki Apple. Wydania z prawdziwym podpisem nie sprawdzono. |

Obejrzano zrzuty EN i PL: obraz na żywo, poziomo, ekran główny, lista, pytanie przed wyłączeniem, awaria, brak Xcode, brak symulatorów i błąd Xcode.

## Błędy znalezione w próbie

- Klawisze wciśnięte przed otwarciem kanału wejścia (ok. 0,3 s) ginęły. Pomocnik trzyma je teraz i wysyła po połączeniu.
- iOS dodawał do kółka własny rozpęd: zamiast 3 wierszy lista przewijała się o 11.
- Testy `bc-ui` dla tej karty w ogóle się nie kompilowały.
- Komunikat o nieobsługiwanej wersji odsyłał do programu Simulator, którego w Xcode 27 nie ma.

## Poprawki po przeglądzie

| Uwaga | Co zmieniono | Jak sprawdzono |
|---|---|---|
| Zawieszony pomocnik zostawał po zamknięciu sesji | Pilnuje go osobny wątek: 40 s na gotowość, 1,5 s na zakończenie. Nie zależy od zapisu do pełnego potoku. | Test z żywym programem, który nic nie czyta, i z takim, który nigdy nie jest gotowy. Na symulatorze pomocnik zatrzymany przez `SIGSTOP` zniknął po ponownym połączeniu. |
| Dotyk i klawiatura przełączane razem | Każde ma swój stan. Dotyk przechodzi do `CoreDevice` od razu i już nie wraca. Spóźniona odpowiedź też jest obsłużona. Nieudane wysłanie daje ostrzeżenie, które znika, gdy znów działa, a puszczenie palca lub klawisza jest ponawiane. | Test stanów na atrapach obu kanałów. Na symulatorze z wymuszoną awarią klawiatury dotyk i przeciąganie działały. |
| Wyłączenie cudzej sesji bez pytania | Pytanie jest zawsze. Pomocnik dostaje od CoreSimulator wiadomość o zmianie stanu także przy ukrytym panelu. | Test okna. Symulator uruchomiony ponownie przez `simctl` przy ukrytym panelu: pomocnik się kończy, panel pokazuje listę. |
| Minimalizacja przy nieruchomym ekranie | Pomocnika zatrzymuje wiadomość systemu o niewidocznym oknie, a nie następna klatka. | Test okna bez ani jednej klatki. Na symulatorze z nieruchomym ekranem: odczyt zatrzymany, pomocnik 0,0%, po przywróceniu działa. |
| Utrata kanału obrazu, zła klatka, błędy startu | Sesja kończy się komunikatem. Sprawdzane są wymiary i obie płaszczyzny. Powiadomienie o końcu kanału powstaje przed startem procesu, a każdy błąd sprząta po sobie. | Testy z zamkniętym kanałem i 6 rodzajami złych klatek. Każde z 17 wywołań systemu zawodzi po kolei: bez procesu, pliku i portu. |
| `simctl` bez pewnego limitu czasu | Wynik trafia do pliku, nie do potoku, więc nie ma na co czekać ani wątków, które mogą zostać. Po czasie ginie cała grupa procesów. Polecenia przyjmują tylko pełny UUID. | Testy z potomkiem, który trzyma wyjście, oraz z `all`, `booted`, nazwą i innymi zapisami. |

**Dodatkowy błąd.** Po uruchomieniu symulatora od nowa przy ukrytym panelu stara sesja pokazywała żywy obraz, ale przez 18 s nie dotarło żadne kliknięcie ani klawisz, bez ostrzeżenia. Usuwa go wiadomość o zmianie stanu.

**Nie potwierdzono** na tym Macu, że otwarcie `CoreDevice` zawsze odbiera dotyk staremu kanałowi. Przy symulowanej awarii klawiatury działały oba. Poprawka nie zależy od tego zachowania.

Powtórzone pomiary, kompilacja wydania:

| | Klatki/s | Okno | Pomocnik |
|---|---|---|---|
| Panel widoczny, 4 pomiary | 55,9–60,1 | 11–24% | 4–8% |
| Panel zamknięty, 2 pomiary | 0 | 0,5–1,2% | **0,0%** |
| Okno zminimalizowane, 2 pomiary | 0 | 0,0–0,1% | **0,0%** |
| Nieruchomy ekran, okno zminimalizowane, 2 pomiary | 0 | 0,1–0,2% | **0,0%** |

Najsłabszy wynik (55,9 klatki, 24% i 8%) pochodzi z przebiegu tuż po kompilacji. Przyczyny nie badano.

Obejrzano zrzuty EN i PL: pytanie przed wyłączeniem, ostrzeżenia o dotyku i klawiaturze, awaria, brak Xcode, brak symulatorów, błąd Xcode i obraz na żywo.

## Ograniczenia

- Jeden Mac, jeden iPhone i Xcode 27.3. Nie sprawdzono Xcode 26, Maca z Intelem, iPada ani dłuższej pracy.
- Obsługa dotyku i klawiatury przez `CoreDevice` zależy od prywatnych funkcji Apple. Po zmianie w Xcode dotyk wraca do starszego kanału, a panel mówi, co nie działa.
- Klawiatura wysyła klawisze, nie tekst. Znaki spoza układu amerykańskiego, np. `ö`, są pomijane, a układ wybiera symulator. Polskich znaków nie sprawdzono.
- Na świeżo uruchomionym symulatorze pierwsze kliknięcia i klawisze docierają z opóźnieniem kilku sekund. Nic nie zginęło. Przyczyny nie ustalono.
- Po awarii pomocnika w trakcie otwierania `CoreDevice` następne połączenia do końca działania aplikacji używają starego kanału. Panel ostrzega, że klawiatura nie działa, choć w jednej próbie działała.
- Awaria wysłania dotyku i spóźniona odpowiedź `CoreDevice` są sprawdzone tylko na atrapach.
- Bardzo szybkie kółko przewija mniej, niż wynika z ruchu. Przeciąganie myszą z zatrzymaniem przed puszczeniem może nadal dać rozpęd.
- iPhone nie obsługuje pozycji do góry nogami, więc jedno z czterech kliknięć obrotu nic nie zmienia.
- Wielu palców nie ma.

## Sprawdzenie kodu

`cargo fmt --all -- --check`, Clippy całego projektu z `-D warnings` i testy `bc-devices`, `bc-platform`, `bc-ui`, `bc-i18n`, `bc-app`: 305 zaliczonych, 1 pominięty. Testy `bc-devices` budują małe programy z [`tests/native`](../../crates/bc-devices/tests/native) kompilatorem z Xcode i nie potrzebują symulatora. Dla Windows przeszedł tylko Clippy `bc-devices`. Pozostałych pakietów nie da się skompilować na Macu bez narzędzi Microsoftu, więc sprawdzi je CI.

## Powtórzenie

```sh
export UDID=... BETTER_CODE_DATA_DIR=$(mktemp -d) BETTER_CODE_AGENTS_DIR=$(mktemp -d)
(cd docs/testy/pnl-12b-ios && ./fixture.sh)          # albo --still: nieruchomy ekran
cargo build --release -p bc-app --features bc-ui/visual-test --bin better-code
BC_UI_CAPTURE=$PWD/target/urzadzenie.png BC_UI_WINDOW=1280x820 BC_UI_FILES_WIDTH=420 \
  BC_UI_DEVICE=live BC_UI_DEVICE_ID=$UDID \
  BC_UI_DEVICE_STEPS="activate wait:2000 measure:10 toggle wait:2000 measure:10" \
  target/release/better-code
# Dotyk: najpierw fixture.sh z PNL-12a, bo tam środek ekranu zmienia kolor.
cargo run --release -p bc-devices --example simulator -- $UDID show wait:3000 latency:20
```

Pozostałe kroki opisuje [`visual/device.rs`](../../crates/bc-ui/src/visual/device.rs). Brak Xcode: `BC_UI_DEVICE=real` pod `sandbox-exec` z zakazem odczytu `/Applications/Xcode.app`.
