# GIT-05, GIT-06, GIT-18 · cofanie zmian agenta

16 grudnia 2026 r., MacBook Air M1 (16 GB), macOS 27.2 arm64, Git 2.52. Repozytoria tymczasowe, atrapa agenta (`scripts/tests/mock-acp.cjs`, polecenie „Change…”), bez kont.

## Jak to działa

- Przed turą i po niej powstaje zapis folderu: commit bez rodzica w `refs/better-code/checkpoints/<tura>/{before,after}`, zbudowany w osobnym indeksie. Hooki repozytorium się nie uruchamiają. Identyfikatory są w bazie (migracja 17). Gdy baza i Git się różnią, rację ma Git, a baza jest poprawiana.
- Gdy zapis się nie uda, tura działa dalej, ale nie ma przycisku pod odpowiedzią.
- Pod odpowiedzią jest przycisk „3 zmienione pliki”. Otwiera w panelu zmiany tury: lista jest zarazem podglądem cofnięcia.
- Zaznaczone są tylko pliki, których zmianę zgłosił agent. Zmiana bez zgłoszenia (polecenie, inny program, użytkownik) i plik zapisany w czasie tury także w Better Code czekają na decyzję użytkownika.
- Przed cofnięciem powstaje kopia obecnego stanu. Pliki przechodzą przez dziennik w `.git/better-code/undo`, więc przerwane cofanie można dokończyć albo odwrócić. Cofnięcie można też w całości przywrócić.

## Co zostaje bez zmian, z podanym powodem

Plik zmieniony po turze, plik w indeksie, plik z filtrem Git (także LFS), submoduł oraz plik, którego stan sprzed tury nie jest pewny: większy niż 10 MB, wyglądający na sekret (np. `.env`) albo wcześniej ignorowany. Niezapisany tekst w edytorze, pracujący agent, konflikt i trwające scalanie blokują całe cofanie.

## W oknie (`BC_UI_CHANGES=turns`, szeroki i wąski panel)

Tura zmienia trzy pliki, jeden bez zgłoszenia. Cofnięcie dwóch, przywrócenie, praca użytkownika po turze, która zostaje, i przerwane cofanie. Przerwanie odtworzono podłożonym dziennikiem bez przenoszenia plików.

Zrzuty: [zmiany tury, angielski, ciemny](git-05/en.png), [plik zmieniony po turze, polski, jasny](git-05/pl.png), [przerwane cofanie, angielski, jasny](git-05/en-cut.png), [wąski panel, polski, ciemny](git-05/pl-narrow.png). Listę otwarto metodą, a nie kliknięciem.

## Testy

- `bc-platform/src/git/checkpoints/tests.rs`, prawdziwy Git: bajty indeksu, HEAD i gałęzie bez zmian; cofnięcie i przywrócenie; zmiany po turze; pliki wcześniej ignorowane, duże i sekrety; podfolder repozytorium bez commita; commit agenta; zamiana pliku z folderem; końce linii; łącza i prawa; hooki; przerwanie po każdym z 4 przeniesień, dokończone i odwrócone; praca użytkownika po przerwaniu.
- `bc-agent/tests/stdio.rs`: zapis po turze powstaje przed kolejną wiadomością z kolejki, a stan w bazie jest poprawiany według Gita.
- `bc-store`: migracja z wersji 16. `bc-ui`: domyślny wybór plików.

Te same polecenia Git w repozytorium z 20 000 plików, z 3000 zmienionych: 1,9 s za pierwszym razem, 0,5 s za kolejnym.

## Ograniczenia

- Cofają się tylko pliki. Rozmowa zostaje, a agent nie dostaje informacji o cofnięciu. Commity i zmiany gałęzi z tury zostają.
- Zamknięcie aplikacji w trakcie tury: zapis końca powstaje przy następnym otwarciu rozmowy (GIT-05b). Zawiera wszystkie zmiany od początku tury, więc żaden plik nie jest zaznaczony. `BC_UI_CUT` sprawdza to na macOS po nagłym końcu procesu.
- Zapis trzyma treść tak jak Git, więc plik z mieszanymi końcami linii może wrócić z ujednoliconymi.
- Refy nie zapewniają poufności: kto czyta repozytorium na tym komputerze, odczyta zapisane pliki. `git push --mirror` wyśle je na serwer. Trzymanych jest 200 ostatnich tur.
- Zmian użytkownika w innym edytorze, w tym samym pliku i w czasie tury, nie da się odróżnić od zmian agenta. Zostają w kopii sprzed cofnięcia.

## Czego nie sprawdzono

- Okna na komputerze z Windows. Testy Gita działają tam w CI.
- Prawdziwych agentów i prawdziwego zaniku zasilania.
- Katalogu Git na innym dysku niż pliki projektu.

## Prawdziwy GitHub

16 grudnia 2026 r. za zgodą właściciela, na `9836239`, w prywatnym repozytorium testowym przez HTTPS i logowanie zapisane w Git. Jeden przebieg bez okna: commit, push nowej gałęzi i kolejnych commitów, cofnięcie i przywrócenie tury (ukryte refy nie trafiły na serwer), przejście na gałąź znaną tylko serwerowi, odmowa pushu, gdy serwer miał nowsze commity, oraz błąd dla nieistniejącego repozytorium. Podpisywania commitów nie sprawdzono.
