# DSK-03i · aktualizacja zamontowanego AppImage na Linuksie

Próba z 15 grudnia 2026 r. Kod aplikacji z `5d070ab`, skrypty próby z `7dc895c`.

## Wynik

| Środowisko | Wynik |
|---|---|
| GitHub Actions, Ubuntu 24.04, x86_64 ([przebieg](https://github.com/whoyoux/better-code-rust/actions/runs/49528151037)) | Oba scenariusze przeszły |
| Docker Desktop na MacBooku, kontener Ubuntu 24.04, jądro 6.12, arm64 | Oba scenariusze przeszły |

W obu środowiskach: X11 (Xvfb) z menedżerem okien Openbox, Vulkan programowy
z Mesa, AppImage zamontowany przez FUSE, klawiatura i mysz z `xdotool`,
zamknięcie okna przez menedżer okien. Jedyny agent to
[atrapa ACP](../../scripts/tests/mock-acp.cjs) w miejscu adaptera Claude,
w osobnym katalogu domowym, danych i adapterów.

1. **Aktualizacja.** W 1.4.0 wysłano wiadomość i dostano odpowiedź. Aplikacja
   pobrała z lokalnego serwera podpisane 1.4.1 i kopię 1.4.0 do odzyskiwania.
   Plik AppImage nie zmienił się do zamknięcia okna. Po wyjściu był bajt w bajt
   równy 1.4.1, a baza miała sumę ze znacznika próby i nie miała dziennika WAL.
   Przy wyłączonym serwerze 1.4.1 potwierdziło pierwszy start, zachowało historię
   i wznowiło starą rozmowę (`session/load`, odpowiedź z wcześniejszym kontekstem).
2. **Powrót.** Po drugiej instalacji w miejscu `update-trial.db` utworzono
   katalog, który blokuje otwarcie bazy. Dwa starty 1.4.1 zakończyły się błędem,
   `starts` wyniósł 1 i 2, a baza się nie zmieniła. Trzeci start bez serwera
   przywrócił 1.4.0 i sam otworzył okno z komunikatem „Wersja 1.4.1 nie uruchomiła
   się. Przywrócono 1.4.0 i zablokowano wadliwą aktualizację.” Historia bez zmian.
   Po włączeniu serwera 1.4.0 sprawdziło wydanie, ale nie pobrało zablokowanego 1.4.1.

Na końcu nie został zamontowany żaden AppImage, a `integrity_check`
i `foreign_key_check` nie wykazały błędów.

## Jak powtórzyć

Uruchom ręcznie workflow [Linux update trial](../../.github/workflows/linux-update.yml).
Nie używa sekretów i niczego nie publikuje. Zrzuty i logi są w `trial-results`.
Lokalnie na Linuksie, z pakietami z tego workflowu i `vpk` 1.2.161:

```sh
bash scripts/tests/appimage-build.sh /tmp/builds
bash scripts/tests/appimage-desktop.sh /tmp/builds /tmp/results
```

W kontenerze potrzebne są `--privileged` i `--device /dev/fuse`.

[Skrypt budowania](../../scripts/tests/appimage-build.sh) pracuje na kopii `HEAD`.
Zmienia w niej wersję, klucz publiczny na jednorazowy, adres wydań na
127.0.0.1 z dozwolonym HTTP i warunek, który przy lokalnym HTTP pomija kopię
do odzyskiwania. Pomija też testy workspace, bo sprawdzają one produkcyjne
wartości. Reszta kodu, `xtask release --velopack` i podpisywanie manifestu
pozostają bez zmian.

## Granice próby

- Bez GNOME, KDE, Waylanda i prawdziwego GPU. Uruchamiano z powłoki, nie z menedżera plików.
- Bez prawdziwego GitHuba, klucza produkcyjnego i kont dostawców.
- Przycisku „Uruchom ponownie teraz” nie kliknięto. Restart po instalacji sprawdził tylko powrót do 1.4.0.
- Awarię wywołała przeszkoda przy bazie. Wadliwego programu, który nie dochodzi do
  `main`, nie sprawdzono. Na Linuksie nie ma osobnego programu startowego jak na Windows.

## DSK-03m · komunikat po nieudanym starcie, `edb29b9`

Wcześniej błąd próbnego startu trafiał tylko na standardowe wyjście błędów.
Teraz pokazuje go [małe okno](../../crates/bc-ui/src/failure.rs) z przyczyną
i informacją, czy następny start przywróci poprzednią wersję. Zamyka je przycisk,
Enter, Esc lub zamknięcie okna, a program kończy się kodem 1.

- **Linux x86_64** ([przebieg](https://github.com/whoyoux/better-code-rust/actions/runs/49539503709)):
  cała próba z tego raportu z dwiema awariami. Pierwsza występuje przed startem GPUI
  (baza próbna nie daje się otworzyć), a `state.lock` jest wolny już przy otwartym
  komunikacie. Druga występuje po pierwszej klatce (oryginał bazy zmienił się w trakcie próby).
  Licznik 1 i 2, oba komunikaty, potem powrót offline do 1.4.0.
- **macOS 27.2 arm64:** te same dwie awarie w lokalnej paczce `.app` z układem Velopack,
  atrapą `UpdateMac` i ręcznie przygotowanym `attempt.json`. Oba komunikaty, baza bez zmian,
  zwykły start po usunięciu przeszkody. Samego powrotu nie powtarzano.
- **Windows:** błędy przed `main` nadal pokazuje program startowy (DSK-03j). Późniejsze
  pokaże to samo okno, sprawdzone tylko kompilacją i testami w CI.

Nagłe zamknięcie nowej wersji (panika, sygnał) przed pierwszą klatką nadal
nie pokazuje komunikatu. Licznik i powrót wtedy działają.
