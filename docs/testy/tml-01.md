# TML-01 · długie rozmowy

15 grudnia 2026 r., MacBook Air M1 (16 GB), macOS 27.2 arm64. Kod `bd5c8c3` porównany z `4d316b0`, tryb release, SQLite na dysku lokalnym. Każda liczba pochodzi z jednego przebiegu.

## Dane i sposób pomiaru

Sztuczną rozmowę tworzy [`long_history`](../../crates/bc-store/examples/long_history.rs): tury różnej długości, co siódma z odpowiedzią powyżej 4 KB, narzędzia z wyjściem i różnicami, rozumowanie, zgody, załączniki i koszt. Pomiar wykonuje [`BC_UI_LONG=measure`](../../crates/bc-ui/src/visual/long.rs) w prawdziwym oknie. Wysyła zdarzenia kółka myszy i mierzy na wątku okna ich obsługę, układ i przygotowanie klatki. Nie mierzy pracy karty graficznej ani odświeżania ekranu. Pamięć to RSS procesu (pusta rozmowa: ok. 108 MiB).

```sh
cargo build --release --locked -p bc-store --example long_history
cargo build --release --locked -p bc-app --features bc-ui/visual-test --bin better-code
export BETTER_CODE_DATA_DIR=$(mktemp -d) BETTER_CODE_AGENTS_DIR=$(mktemp -d)
target/release/examples/long_history 5000
BC_UI_LONG=measure BC_UI_CAPTURE=/tmp/long.png target/release/better-code
```

## Wyniki

Przed zmianą lista rysowała już tylko widoczne tury, ale otwarcie czytało całą historię i dla każdej tury tworzyło widok tekstu.

| Tury | Otwarcie przed → po | Najdłuższy zastój okna przed → po | Pamięć po otwarciu przed → po |
|---|---|---|---|
| 100 | 44 → 34 ms | 40 → 13 ms | 134 → 129 MiB |
| 2 000 | 299 → 38 ms | 253 → 31 ms | 567 → 134 MiB |
| 5 000 | 686 → 41 ms | 596 → 10 ms | 1245 → 134 MiB |
| 10 000 | 1334 → 48 ms | 1176 → 10 ms | 2377 → 137 MiB |

Zastój nie obejmuje pierwszej klatki z rozmową: po zmianie zajmuje ona od 2 do 20 ms.

Przewijanie rozmowy z 10 000 tur:

| Próba | p50 przed → po | p95 przed → po | Najdłuższa klatka przed → po |
|---|---|---|---|
| W górę po 120 px, 600 klatek | 2,8 → 2,0 ms | 4,9 → 4,6 ms | 8,6 → 9,0 ms |
| W dół po 120 px, 300 klatek | 2,8 → 2,0 ms | 4,2 → 4,9 ms | 7,5 → 7,4 ms |
| Szybko w górę po 2500 px, 600 klatek | 2,8 → 4,1 ms | 4,5 → 7,1 ms | 8,4 → 11,2 ms |

- Żadna klatka nie przekroczyła 16,7 ms i w żadnej nie było widać niewczytanej tury.
- Szybkie przewijanie kosztuje więcej, bo w jego trakcie powstają widoki doczytywanych tur.
- Skok w odległe miejsce (jak przeciągnięciem paska) pokazuje treść po 29–36 ms. Do tego czasu widać „Wczytywanie rozmowy…”.
- Po wszystkich próbach proces zajmował 195 MiB, a w pamięci było 160 tur.
- Doczytanie ani razu nie przesunęło widoku, a 300 z 300 kroków „w górę i z powrotem” wróciło w to samo miejsce. Pierwsza wersja nie trafiła w 1 z 300: odpowiedzi powyżej 4 KB są parsowane w tle, po zmierzeniu tury. Teraz tura jest wtedy mierzona ponownie.

## Próba z atrapą ACP

`BC_UI_LONG=live` na 5000 tur, z [`mock-acp.cjs`](../../scripts/tests/mock-acp.cjs) w miejscu adaptera Claude. Użytkownik czyta starszą część, a w tym czasie:

- odpowiedź dopisuje się na końcu, agent pyta o zgodę, dostaje ją i rusza następna wiadomość z kolejki. Widok stoi w miejscu;
- rozwinięte narzędzie zostaje rozwinięte po przejściu o tysiące tur, a sąsiednie tury są zwalniane z pamięci;
- po zmianie szerokości okna pasek nadal obejmuje całą rozmowę;
- łączny koszt obejmuje także niewczytane tury.

`BC_UI_LONG=restored` po ponownym uruchomieniu: obie nowe tury wróciły z rozumowaniem, narzędziem, zgodą i całym tekstem w tej samej kolejności. Przeszły też wcześniejsze scenariusze okna: kolejka, rozumowanie i załączniki, także po restarcie.

Zrzuty obejrzano po angielsku w ciemnym i po polsku w jasnym motywie: koniec rozmowy oraz strona, której nie udało się odczytać („Spróbuj ponownie”).

## Nie sprawdzono

- Windows i Linuksa na urządzeniu (tylko CI), prawdziwego gładzika i przeciągania paska myszą.
- Prawdziwych rozmów i agentów oraz pojedynczych tur z setkami narzędzi.
- Samego kliknięcia „Spróbuj ponownie”; błąd odczytu na zrzucie był podstawiony.
- Rozmowy, która urosła do tysięcy tur bez ponownego uruchomienia: tury wysłane w bieżącej sesji zostają w pamięci.
