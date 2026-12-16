# GIT-14 · gałęzie

16 grudnia 2026 r., MacBook Air M1 (16 GB), macOS 27.2 arm64, Git 2.52. Repozytoria tymczasowe, atrapa agenta (`scripts/tests/mock-acp.cjs`), bez kont.

## W oknie (`BC_UI_CHANGES=branches`)

- nowa gałąź z wpisanej nazwy, klawiszem Enter;
- przejście na gałąź, w której otwarty plik jest inny: niezapisany tekst zostaje w edytorze, a pasek pyta, która wersja ma zostać. Niezatwierdzona zmiana w innym pliku przechodzi razem z użytkownikiem;
- Git odmawia, bo przejście nadpisałoby zmiany: lista zostaje otwarta i wymienia pliki, gałąź i pliki bez zmian;
- agent w trakcie pracy: ostrzeżenie, Enter niczego nie robi.

Zrzuty: [odmowa, angielski, ciemny](git-14/en.png), [niezapisany tekst, polski, jasny](git-14/pl.png), [pracujący agent, polski, ciemny](git-14/pl-agent.png). Listę otwarto metodą, a nie kliknięciem.

## Testy

- `bc-platform/src/git/branches.rs`, prawdziwy Git: zmiany idące razem z użytkownikiem (także te w indeksie), zmiany i pliki spoza Gita, które zatrzymują przejście, gałąź z polską literą, gałąź istniejąca tylko na serwerze, gałąź otwarta w innym worktree, niedozwolone i zajęte nazwy, repozytorium bez commita, trwające scalanie.
- `bc-ui/src/branches.rs`: wyszukiwanie z dokładną nazwą na początku, blokada, gdy agent pracuje w innym folderze tego samego repozytorium.

## Decyzja

Praca agenta blokuje zmianę gałęzi zamiast prosić o potwierdzenie. Warunek odbioru dopuszczał oba rozwiązania, a blokada nie podmieni agentowi plików w połowie pracy.

## Czego nie sprawdzono

- Okna na komputerze z Windows. Testy Gita działają tam w CI.
- Usuwania, zmiany nazwy i pobierania gałęzi: nie ma ich w zakresie.

## Prawdziwy GitHub

16 grudnia 2026 r. za zgodą właściciela, na `9836239`, w prywatnym repozytorium testowym przez HTTPS i logowanie zapisane w Git. Jeden przebieg bez okna: commit, push nowej gałęzi i kolejnych commitów, cofnięcie i przywrócenie tury (ukryte refy nie trafiły na serwer), przejście na gałąź znaną tylko serwerowi, odmowa pushu, gdy serwer miał nowsze commity, oraz błąd dla nieistniejącego repozytorium. Podpisywania commitów nie sprawdzono.
