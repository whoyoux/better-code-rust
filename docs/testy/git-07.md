# GIT-07 · panel zmian

16 grudnia 2026 r., MacBook Air M1 (16 GB), macOS 27.2 arm64. Repozytoria tymczasowe tworzone przez próbę, bez kont i agentów.

## W oknie (`BC_UI_CHANGES=steps`)

Prawdziwe okno, panel szeroki (760 px, lista i różnica obok siebie) i wąski (340 px, jedno albo drugie). Przeszło:

- konflikt na początku listy, potem plik nowy, zmieniony, usunięty, przemianowany, binarny i za duży (2,8 MB), każdy z właściwym znakiem i treścią albo wyjaśnieniem;
- plik zmieniony, dodany i usunięty na dysku: lista i otwarta różnica odświeżają się same;
- strzałki zmieniają plik, Enter otwiera go w edytorze, Escape wraca do listy albo zamyka panel;
- niezapisany tekst z edytora zostaje po wejściu do zmian i powrocie, a różnica mówi, że go nie zawiera;
- gałąź względem `main` od miejsca, w którym się rozeszły: tylko zatwierdzone zmiany.

Zrzuty: [angielski, ciemny](git-07/en.png), [polski, jasny, konflikt](git-07/pl.png). Wybór pliku, źródła i otwarcie panelu uruchomiono metodą, a nie kliknięciem.

## Duże repozytorium (`BC_UI_CHANGES=large`, kompilacja bez optymalizacji)

20 000 plików, z czego 3000 zmienionych: lista po 536 ms, 434 klatki w 8 s, najdłuższa 16,3 ms. Git pracuje poza wątkiem okna. Następny odczyt czeka co najmniej 2 s i dziesięć razy dłużej, niż trwał poprzedni.

## Testy

- `bc-platform/src/git/changes.rs`, prawdziwy Git: polskie nazwy, emoji, nazwa od myślnika, podfolder repozytorium, plik usunięty z indeksu i nadal obecny na dysku, repozytorium bez commita, brak repozytorium, brak gałęzi głównej, `main` względem `origin/main`, konflikt i dowiązanie. Indeks użytkownika po odczycie jest bajt w bajt taki sam.
- `bc-ui/src/diff.rs`: trzy odległe zmiany w pliku o 20 tys. wierszy to trzy zmiany. Wcześniej tak duży plik wyglądał na wymieniony w całości.

## Czego nie sprawdzono

- Okna na komputerze z Windows. Testy Gita działają tam w CI.
- Zaznaczania i kopiowania tekstu różnicy: nie ma go jeszcze.
