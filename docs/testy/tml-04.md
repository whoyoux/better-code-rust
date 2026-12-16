# TML-04 · kolorowanie kodu

15 grudnia 2026 r., MacBook Air M1 (16 GB), macOS 27.2 arm64, tryb release. Jeżeli nie podano inaczej, liczba pochodzi z jednego przebiegu.

## Wybór biblioteki

Budowanie od zera (`cargo build --release -p bc-app`) z pobranymi już zależnościami:

| Wariant | Czas budowania | Program | Program po gzip |
|---|---|---|---|
| Bez kolorowania (`0e8a325`) | 223 s | 47,6 MB | 16,5 MB |
| **`syntect` i `two-face` wprost (wybrany)** | 232 s | 49,1 MB | 17,6 MB |
| `syntect` z GPUI Kit | 235 s | 49,1 MB | 17,6 MB |
| `tree-sitter`: Rust, TypeScript, TSX, Python, Markdown i JSON | 236 s | 53,5 MB | 17,3 MB |
| `tree-sitter`: wszystkie języki GPUI Kit | 244 s | 98,8 MB | 21,4 MB |

Wybrano `syntect`: 175 składni kosztuje 1,6 MB, całość jest w Ruście, a nazwy fragmentów (zakresy TextMate) są te same, których używa `tokenColors` w motywach VS Code (SET-09). Używamy go wprost, bo GPUI Kit nie udostępnia swojego kolorowania poza blokami rozmowy i edytorem. Edytor z GIT-11 może dostać to samo kolorowanie przez publiczny `InputHighlighter`; tego jeszcze nie próbowano.

Licencje: `syntect`, `fancy-regex` i `bincode` MIT, `two-face`, `bit-set` i `bit-vec` MIT lub Apache 2.0. Definicje składni według listy `two-face`: MIT, Apache 2.0 i BSD, bez GPL. Ich teksty trafiają do paczki jako `LICENSE-Syntaxes.txt`, a test pilnuje, żeby były aktualne.

## Czy okno się zatrzymuje

`BC_UI_CODE=large` ([próba](../../crates/bc-ui/src/visual/code.rs)) mierzy na wątku okna układ i przygotowanie klatki, bez pracy karty graficznej.

| Próba | p50 | p95 | Najdłuższa klatka |
|---|---|---|---|
| Plik 2 MB (Rust) w trakcie czytania kolorów | 0,6 ms | 0,9 ms | 2,0 ms |
| Plik 2 MB (TypeScript) w trakcie czytania kolorów | 0,7 ms | 0,9 ms | 3,1 ms |
| Agent dopisuje blok kodu do 47 KB | 5,8 ms | 10,6 ms | 11,7 ms |
| To samo bez kolorów | 3,1 ms | 3,5 ms | 6,6 ms |
| Zmiana motywu przy tym bloku | 10,1 ms | 10,8 ms | 16,2 ms |
| Cztery bloki po 44 KB naraz | 8,3 ms | 8,7 ms | 22,7 ms |
| To samo bez kolorów | 4,5 ms | 5,2 ms | 20,4 ms |

- Kolory pliku i różnic czyta wątek w tle, od góry, po 32 KB. Początek pliku ma je od razu, a koniec pliku 2 MB po 6 s (Rust) lub 21 s (TypeScript). Do tego czasu tekst jest bez kolorów.
- W rozmowie początek bloku czyta wątek w tle, a wątek okna tylko dopisywane fragmenty do 1 KB. Pierwsza wersja czytała bloki w wątku okna: długi blok TypeScript zatrzymałby je na ok. 0,5 s.
- Otwarcie rozmowy z 5000 tur trwa 39–41 ms z kolorami bloków i 40–41 ms bez nich (po 3 przebiegi na tym samym kodzie).
- Przy bloku 47 KB dopisywanym w 240 krokach proces zajmował 603 MiB, a bez kolorów 282 MiB. Wyjaśnienie: [TML-04d](#tml-04d--pamięć-przy-długim-bloku).

## Kolory

Zrzuty `BC_UI_CODE=show` i `diffs`: Rust, TypeScript, JSON, Python i Markdown mają kolory w blokach rozmowy i w różnicach, w ciemnym motywie po angielsku i w jasnym po polsku. W panelu obejrzano Rust, TypeScript, JavaScript i Markdown. Python i JSON w panelu sprawdzają testy jednostkowe tego samego kodu. Jasne zrzuty powstają po zmianie z ciemnego motywu w tym samym oknie, więc pokazują też, że zmiana działa od razu.

## Ograniczenia

- PowerShell nie ma kolorów: jego definicja wymaga silnika wyrażeń w C, którego nie dołączamy.
- Wiersz dłuższy niż 4000 bajtów i blok w rozmowie większy niż 256 KB zostają bez kolorów.
- Nie sprawdzono Windows na urządzeniu ani odpowiedzi prawdziwych agentów.

## TML-04d · pamięć przy długim bloku

16 grudnia 2026 r., rewizja `5ceede6`, ten sam MacBook i ta sama próba, `vmmap` i `malloc_history` po ostatnim kroku.

| | Z kolorami | Bez kolorów |
|---|---|---|
| Proces (RSS) | 602 MiB | 286 MiB |
| Pamięć naprawdę używana | 182–187 MB | 169 MB |
| Zwolniona, którą trzyma alokator macOS („Malloc Large (empty)”) | 301 MB | 0 |
| RSS z `MallocLargeCache=0` | 302 MiB | – |

Kolory zajmują ok. 15 MB, a nic nie wycieka. GPUI Kit w każdej klatce kopiuje listę stylów całego bloku (`CodeBlock::highlighted_styles`), za każdym razem trochę większą. System odkłada zwolnione kawałki do ponownego użycia. To kod biblioteki i zachowanie systemu, więc niczego nie obchodzimy: wyłączenie tej pamięci podręcznej wydłuża klatkę z 5,6 do 6,7 ms. Przy okazji poprawiono u nas drobną rzecz: kolejne stany rosnącego bloku nie zostają już w pamięci kolorów.

Używane 150–170 MB to głównie wzorce języków przygotowane przy pierwszym użyciu, w tej próbie sześciu. PowerShell dodaje ok. 20 MB.
