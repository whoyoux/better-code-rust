# GIT-12 · commit i push

16 grudnia 2026 r., MacBook Air M1 (16 GB), macOS 27.2 arm64, Git 2.52. Wyłącznie repozytoria tymczasowe. „Serwer” to repozytorium na dysku, bez kont i sieci.

## W oknie (`BC_UI_CHANGES=publish`)

- na początku nie jest zaznaczony żaden plik, a ⌘Enter bez zaznaczonych plików niczego nie robi;
- plik z niezapisanym tekstem: ostrzeżenie z przyciskiem „Zapisz”. Commit zawiera tekst z dysku, a niezapisany zostaje w edytorze;
- hook odrzuca commit: widać jego komunikat, opis i zaznaczenie zostają, historia bez zmian;
- commit zawiera tylko zaznaczony plik, drugi zmieniony zostaje na liście;
- „Wypchnij” najpierw pokazuje liczbę commitów, ich tytuły i miejsce. Do potwierdzenia na serwerze niczego nie ma, potem jest dokładnie ten commit.

Zrzuty: [angielski, ciemny](git-12/en.png), [polski, jasny](git-12/pl.png). Commit uruchomiono klawiszami, a zaznaczenie pliku, pytanie o push i potwierdzenie metodami, a nie kliknięciem.

## Testy (`bc-platform/src/git/publish.rs`, prawdziwy Git)

- Wybrane pliki: zmieniony, usunięty, przemianowany, nowy, o nazwie od myślnika i o nazwie będącej wzorcem. To, co użytkownik dodał do indeksu, zostaje w nim i nie trafia do commita.
- Pierwszy commit, także z podfolderu repozytorium.
- Hook odrzuca commit: wpisy indeksu, historia i pliki bez zmian. Hook widzi tylko wybrane pliki.
- Brak nazwy autora: komunikat z dwoma poleceniami. Git nie zgaduje nazwy z nazwy komputera.
- Trwające scalanie: odmowa przed commitem.
- Push: gałąź trafia pod swoją nazwę, także gdy śledzi `origin/main`. Serwer z cudzym commitem odmawia i nic nie zostaje nadpisane, nawet gdy ustawienia repozytorium proszą o wymuszenie. Zmiana gałęzi po pytaniu zatrzymuje push. Hook `pre-push` i brak zdalnego repozytorium dają komunikat.
- Hasło z adresu zdalnego nie pojawia się w komunikatach.

## Znaleziony błąd

Pytanie o push zaraz po commicie korzystało z poprzedniego odczytu. Kontrola przed wysłaniem zatrzymała push, a pytanie czyta teraz stan na nowo.

## Czego nie sprawdzono

- Kluczy SSH i podpisywania commitów. Aplikacja nie pyta o hasło: korzysta z tego, co Git ma skonfigurowane, i pokazuje błąd.
- Okna na komputerze z Windows. Testy Gita działają tam w CI.

## Prawdziwy GitHub

16 grudnia 2026 r. za zgodą właściciela, na `9836239`, w prywatnym repozytorium testowym przez HTTPS i logowanie zapisane w Git. Jeden przebieg bez okna: commit, push nowej gałęzi i kolejnych commitów, cofnięcie i przywrócenie tury (ukryte refy nie trafiły na serwer), przejście na gałąź znaną tylko serwerowi, odmowa pushu, gdy serwer miał nowsze commity, oraz błąd dla nieistniejącego repozytorium. Podpisywania commitów nie sprawdzono.
