# PNL-12a · symulator iOS, próba techniczna

17 grudnia 2026 r., MacBook Air M1 (16 GB), macOS 27.2.1 arm64, Xcode 27.3 (27C47), iPhone 17 z iOS 27.0, GPUI `gpui-fast` 0.1.22, `expo-device-hub` 0.26.1, Node 26.15. Na `9c9ad19`. Bez kont i bez zmian w aplikacji. Android nie był częścią tej próby.

**Wniosek: robimy własny moduł iOS.** Droga natywna daje pełne 60 klatek i skraca reakcję na dotyk o ok. 33 ms, czyli o dwie klatki. Zużycie procesora jest niższe o ok. jedną czwartą, a nie wielokrotnie. Kodu próbnego nie wolno przenieść wprost: zajmuje wątek okna przez ok. 11 ms w każdej klatce.

## Wyniki

Po 8 przebiegów na wariant, każdy 15 s po 3 s rozgrzewki. Mediana, w nawiasie zakres.

| | Natywnie | `expo-device-hub` |
|---|---|---|
| Nowe klatki na sekundę | **60,0** (60,0–60,0) | 54,0 (53,3–54,4) |
| Dotyk → zmiana w oknie, mediana | **32,6 ms** | 66,3 ms |
| Dotyk, średnia / 95. percentyl | **26,7 / 34,1 ms** | 59,5 / 83,2 ms |
| Dotyk, zakres | 13,9–35,1 ms | 33,0–83,6 ms |
| Procesor: cały tor obrazu | **39%** (37–40) | 54% (46–55) |
| – program z oknem | 39% | 23% |
| – Node z modułem `serve-sim` | – | 18% |
| – usługi kodowania i dekodowania wideo | – | 13% |
| Procesor: cały system | 163% (159–184) | 192% (179–231) |
| Karta graficzna, orientacyjnie | 16% (14–18) | 3% (0–8) |

100% to jeden rdzeń. Cały system bez podglądu, z działającym symulatorem, zużywał 86% (78–89). Sam podgląd dokłada więc ok. 78 punktów natywnie i 106 przez `expo-device-hub`. `WindowServer` zużywa w obu wariantach tyle samo (32% i 34%).

Dotyk to 152 próby na wariant. Żaden nie zginął. Pierwszy dotyk po połączeniu liczony jest osobno: 15–66 ms natywnie i 49–66 ms przez `expo-device-hub`. We wcześniejszych przebiegach próbnych pierwszy dotyk natywny zajął raz 567 ms i raz 216 ms. Przyczyny nie ustalono.

Dane każdego przebiegu: [results.jsonl](pnl-12a-ios/results.jsonl).

## Metoda

- **Wspólne okno.** Oba warianty rysuje ten sam program próbny: to samo okno 268 × 583 pkt, `paint_surface`, obraz 1206 × 2622.
- **Natywnie.** `SimulatorKit` → `IOSurface` (BGRA) → Core Image na karcie graficznej → NV12 → `paint_surface`. Dotyk przez `SimDeviceLegacyHIDClient`.
- **`expo-device-hub`.** Moduł `serve-sim` z paczki używanej przez T3 Code, z jego domyślnymi ustawieniami: H.264, 60 klatek, 6 Mb/s, bez skalowania. Strumień idzie potokiem do okna próbnego i dekoduje go VideoToolbox. Dotyk przez `SimHID` z tej samej paczki.
- **Aplikacja w symulatorze.** Zielony pasek porusza się bez przerwy z 60 klatkami, a dotknięcie środka zmienia tło z czarnego na białe i odwrotnie.
- **Dotyk.** Czas od wysłania dotknięcia do klatki, w której środek obrazu zmienił jasność. Następny dotyk czeka na odpowiedź, najwcześniej po 750 ms.
- **Procesor.** Różnica czasu procesów z `ps` oraz czasu rdzeni systemu. Usługi wideo działają poza procesem programu, więc są doliczone osobno.
- **Kolejność.** Naprzemiennie: bezczynność, natywnie, `expo-device-hub`, a w następnej rundzie odwrotnie. Przebieg rusza po 6 s spokoju bez kompilatora. Kompilacja w trakcie unieważnia przebieg: zdarzyło się to raz, w pomiarze bezczynności, i został on powtórzony.
- **Obciążenie.** Średnie obciążenie przed przebiegami 1,8–3,6. Zasilanie z baterii (35–30%), tryb oszczędzania wyłączony.

Wcześniejsza seria, po 5 przebiegów przy większym obciążeniu, dała to samo w klatkach (60 i 53–54) i tę samą przewagę natywnej drogi w dotyku (mediany 17 i 66 ms). Nie ma jej w tabeli, bo nie liczyła usług wideo.

Kolory są poprawne: zielony `#00FF00` w symulatorze ma na zrzucie okna w Display P3 wartość (117, 250, 76), czyli ten sam kolor. Innych kolorów nie mierzono.

## Ograniczenia porównania

- **To nie jest pełna droga T3 Code.** T3 wysyła obraz przez lokalny serwer i dekoduje go w przeglądarce. Próba pomija serwer, sieć i przeglądarkę. Prawdziwy wynik T3 jest więc zapewne gorszy niż w tabeli, ale tego nie zmierzono.
- **Kompilacja bez optymalizacji** w obu wariantach. Procesor w wydaniu będzie niższy. Proporcje mogą się zmienić.
- **Dokładność dotyku to jedna klatka (16,7 ms).** Program sprawdza obraz raz na odświeżenie i wysyła dotyk zaraz po nim, więc wyniki układają się w wielokrotności 16,7 ms. Czas obejmuje reakcję aplikacji w symulatorze, ale nie czas pojawienia się obrazu na ekranie.
- **Dotyk może iść innym kanałem.** Na iOS 27 `serve-sim` najpierw próbuje `CoreDevice`, a dopiero potem starszego kanału użytego w wariancie natywnym. Nie sprawdzono, którego użył, więc część różnicy może wynikać z kanału, a nie z obrazu.
- **54 klatki** to klatki pokazane w oknie. Nie ustalono, czy brakujące gubi koder, czy dwie przychodzą w jednym odświeżeniu.
- **Karta graficzna** to ok. 6 odczytów `ioreg` na przebieg, dla całego systemu. Pokazują kierunek: natywna droga przenosi pracę z kodera wideo na kartę.
- Jeden komputer, jeden symulator, pionowy ekran. Całość w jednym procesie, a moduł ma działać w osobnym (niżej).

## Gdzie idzie czas w drodze natywnej

Profil `sample` (5 s): pobranie i zamiana klatki zajmują ok. 11 ms z 16,7 ms, wszystko na wątku okna. Jest to głównie czekanie:

- ok. 5 ms: `framebufferSurface`. To wywołanie innego procesu, a program robi je w każdej klatce;
- ok. 5 ms: Core Image, razem z czekaniem na kartę graficzną.

W prawdziwym oknie, obok rozmowy i listy plików, gubiłoby to klatki.

## Licencje

- `serve-sim` (Evan Bacon i rozwidlenie Expo): Apache 2.0, z plikiem `NOTICE`. Interfejsy prywatne w [Capture.m](pnl-12a-ios/Capture.m) ustalono na jego podstawie. Przy przenoszeniu kodu zachowujemy licencję i informację o autorach.
- `expo-device-hub`: MIT. `gpui-fast`: Apache 2.0. `objc2-core-video`: Zlib, Apache 2.0 lub MIT.
- `SimulatorKit` i `CoreSimulator` są częścią narzędzi Apple. Ładujemy je z komputera użytkownika i nie dołączamy ich do aplikacji. To biblioteki prywatne, bez dokumentacji i gwarancji. Warunków licencji Xcode nie analizowano.

## Wymagania

- macOS i pełny Xcode z co najmniej jednym systemem iOS. Same narzędzia wiersza poleceń nie mają `SimulatorKit`.
- Uruchomiony symulator. Node.js i `ffmpeg` nie są potrzebne (`expo-device-hub` z Node i zależnościami zajmuje 78 MB).
- Próba nie wymagała uprawnień Dostępność ani Nagrywanie ekranu. Klawiatury nie sprawdzono.

## Kruchość

- Xcode 27 przeniósł `SimulatorKit` z `Developer/Library/PrivateFrameworks` do `Contents/SharedFrameworks`. Program próbny zna tylko nowe miejsce, więc na Xcode 26 nie zadziała. Moduł musi znać oba.
- Nazwy klas, selektory i kolejność argumentów dotyku nie są nigdzie zagwarantowane. Zmiana może dać błąd, ciszę albo awarię. Stąd osobny proces i sprawdzanie każdej funkcji przed użyciem.
- W `serve-sim` widać, że w nowszych systemach wejście przechodzi do `CoreDevice`. Składane telefony nie mają już starszego kanału, a przycisk ekranu głównego wysłany starą drogą jest od Xcode 26 pomijany. Moduł potrzebuje obu kanałów.
- Zasłonięte okno nie rysuje. Program próbny czeka wtedy bez końca, bo wszystko robi podczas rysowania.

## Rekomendacja dla PNL-12b

1. Własny moduł na `SimulatorKit` i `IOSurface`, w osobnym procesie.
2. Uchwyt ekranu pobierać raz i odświeżać po powiadomieniu o zmianie (`surfacesChangedCallback`), a nie w każdej klatce.
3. Zamianę na NV12 robić poza wątkiem okna i bez czekania na kartę. Do okna trafia ostatnia gotowa klatka, kolejka ma najwyżej jedną nowszą.
4. Dotyk: najpierw `CoreDevice`, potem starszy kanał, jak w `serve-sim`. Brak obu to komunikat, a nie cisza.
5. Na początku zmierzyć przekazanie `IOSurface` między procesami, w kompilacji wydania. Tego próba nie sprawdziła, a od tego zależy układ modułu. Próg: 60 klatek, dotyk nie wolniejszy niż tutaj i mniej niż 2 ms na klatkę w wątku okna.
6. Jeśli przekazywanie między procesami zawiedzie, zostaje `serve-sim` jako droga zapasowa: wolniejsza o dwie klatki, ale używalna.

## Czego nie sprawdzono

Przeciągania, wielu palców, klawiatury, ekranu głównego, obrotu, nieruchomego i ukrytego ekranu, ponownego uruchomienia symulatora, Xcode 26, innych komputerów oraz pełnej drogi T3 z przeglądarką.

## Powtórzenie próby

Program jest osobnym projektem w [pnl-12a-ios](pnl-12a-ios) i nie należy do kompilacji aplikacji. W tej sesji użyto gotowej binarki z tych samych źródeł. Potem zmienił się tylko komentarz w `Capture.m`. Przy integracji przeszły formatowanie, Clippy z `-D warnings`, test programu i pełne sprawdzenie §4. Po pomiarach zawężono kończenie zawieszonego okna do programu w katalogu próby.

```sh
cd docs/testy/pnl-12a-ios
export UDID="TU_WPISZ_UDID_IPHONE_17" DEVELOPER_DIR="$(xcode-select -p)"
export HUB=$HOME/.t3/tools/expo-device-hub/0.26.1/node_modules/expo-device-hub
export BETTER_CODE_DATA_DIR="$(realpath "$(mktemp -d)")" BETTER_CODE_AGENTS_DIR=$(mktemp -d)
cargo build
./fixture.sh                         # aplikacja w symulatorze
node bench.cjs 8 > results.jsonl     # ok. 10 minut, okno próbne musi być widoczne
python3 summary.py results.jsonl
xcrun simctl terminate $UDID local.pnl12a.probe
```

Panel urządzeń T3 nie wykrywał symulatora, więc za zgodą właściciela sterowano nim bezpośrednio. Użyto wyłącznie symulatora założonego na tę próbę. Aplikacja próbna jest zamknięta, a symulator pozostał uruchomiony.
