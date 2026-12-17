# WIN-03: powiadomienia, pytania, limit, ustawienia projektu i skróty na Windows

17 grudnia 2026 r., rewizja `32f58ed` z poprawkami z gałęzi `integracja/win-03`, wersja release z `bc-ui/visual-test`. Próby w prawdziwym oknie, na atrapie ACP, w osobnych katalogach danych, bez kont i bez uruchamiania zainstalowanej aplikacji.

| | |
|---|---|
| System | Windows 11 Pro 26H2, 26300.10251, x64, po polsku |
| Ekrany | 2560×1440 i 1920×1080, skalowanie 100% |
| Powłoka | Windows PowerShell 5.1 |

## Wyniki

Wszystkie próby przeszły. Zrzuty okna obejrzano po polsku i angielsku, poza `post`, `titles`, skrótami, edytorem i próbami dodatkowymi (tylko po polsku). Polskie znaki, układ i kontrast są poprawne, nic nie jest ucięte.

| Próba | Wynik |
|---|---|
| `BC_UI_NOTIFY=click`, pl i en | baner pokazał się przy prośbie o zgodę i na końcu tury; każde kliknięcie przywróciło okno i otworzyło właściwą rozmowę |
| `BC_UI_NOTIFY=post`, pl | powrót do okna usuwa powiadomienie |
| `BC_UI_NOTIFY=titles`, pl | przebieg przeszedł; banera z tytułem rozmowy nie udało się obejrzeć, bo próba od razu wraca do okna |
| `BC_UI_ATTACH=long` | 131 999 znaków: ostrzeżenie z liczbą, „Dołącz jako plik”, wysyłanie wyłączone, tekst zostaje |
| `BC_UI_ATTACH=long-sent` | tekst wysłany jako „Wklejony tekst.txt” (215 KB), treść pliku zgodna |
| `BC_UI_ASK` `open`, `filled`, `sent`, `skipped`, `stopped`, `secret` | ciemny motyw po polsku, jasny po angielsku; atrapa dostała odpowiednio odpowiedź, odmowę i anulowanie |
| `BC_UI_ASK=restored` | odpowiedź wraca po ponownym uruchomieniu |
| `BC_UI_DEFAULTS` `file`, `kept`, `reset`, `chat` | źródła wartości są poprawne, niedozwolony tryb i pole są wypisane, agent dostał model z pliku |
| `BC_UI_DEFAULTS`, dodatkowo | działają: folder z polskimi znakami, ścieżka z `\`, plik z BOM i CRLF |
| `BC_UI_KEYS` (nowa) | w terminalu powłoka dostała Ctrl+K, N, O, F i S (kody 11, 14, 15, 6, 19), a okno się nie zmieniło. W polu wiadomości Ctrl+K, F, N i O działają na okno |
| `BC_UI_EDIT=steps` | Ctrl+Y i Ctrl+Shift+Z ponawiają zmianę; Ctrl+F i Ctrl+S w edytorze działają |

Zrzuty: [banery](windows-03/baner.png), [pytanie](windows-03/pytanie-pl.png), [pytanie o klucz](windows-03/pytanie-o-klucz-en.png), [limit](windows-03/limit-pl.png), [ustawienia projektu](windows-03/projekt-pl.png) (ścieżka folderu zasłonięta).

## Powiadomienia na Windows

- Baner ma tylko tytuł („Claude czeka na Twoją zgodę”, „Claude: odpowiedź gotowa”) i „Kliknij, aby otworzyć rozmowę.”. Tytułu ani treści rozmowy w nim nie ma. Jest bez dźwięku i znika po ok. 6 s.
- Potem zostaje w centrum powiadomień. Powrót do okna bez kliknięcia usuwa go także stamtąd.
- **Windows wymaga zarejestrowanego nadawcy.** GPUI sam zapisuje go przy pierwszym powiadomieniu: `HKCU\Software\Classes\AppUserModelId\<identyfikator>`, wartość `DisplayName`. To wystarczyło, skrót w menu Start nie był potrzebny.
- Wydana aplikacja używa `velopack.better-code`. Na tym komputerze skrót instalatora ma ten identyfikator, a wpisu w rejestrze jeszcze nie ma. Powstanie przy pierwszym powiadomieniu.
- Próby używają teraz osobnego nadawcy `better-code.visual-test`, „Better Code (test)”, żeby nie zapisywać nic pod identyfikatorem zainstalowanej aplikacji. Dlatego na zrzucie jest ogólna ikona.
- Po nagłym zakończeniu aplikacji powiadomienie zostaje w centrum. Według kodu GPUI kliknięcie obsługuje tylko proces, który je wysłał, więc takie stare powiadomienie nie otworzy rozmowy. Komentarz przy `listen` w [notices.rs](../../crates/bc-ui/src/notices.rs) („also one left by an earlier run”) nie dotyczy więc Windows. Kliknięcia nie sprawdzono.

## Błąd poprawiony

**Folder zapisany w `settings.json` z `/` dostawał drugi wpis.** Użytkownik wpisuje `projects."C:/praca/projekt"`, a aplikacja zna ten folder jako `C:\praca\projekt`. Odczyt uznawał je za ten sam folder, zapis nie:

1. Wpisz w `settings.json` wysiłek dla projektu pod ścieżką z `/`.
2. W Ustawieniach → Projekt zachowaj ustawienia rozmowy. Powstawał drugi wpis z `\`, a pierwszy przestawał działać.
3. Według kodu usunięcie wartości na tej stronie nie ruszało wpisu z `/`, więc wracała po ponownym uruchomieniu.

Teraz [project.rs](../../crates/bc-app/src/project.rs) zmienia i usuwa wpis w zapisie użytkownika. Pilnuje tego test, a `kept` i `reset` powtórzono w oknie.

Poprawiono też próbę `BC_UI_DEFAULTS=reset`: nie czekała na koniec poprzedniego zapisu i zawieszała się, gdy projekt miał już wartość użytkownika.

## Uwagi

- Ścieżki różniące się tylko wielkością liter (`C:\Praca` i `C:\praca`) są według kodu osobnymi projektami. Nie sprawdzono tego w oknie.
- Ctrl+S w trakcie działania polecenia PowerShella zatrzymuje konsolę (pauza) i nie trafia do programu. Dlatego `BC_UI_KEYS` sprawdza klawisze przy znaku zachęty.

## Jak powtórzyć

- `BC_UI_NOTIFY=click` czeka na kliknięcie każdego z dwóch banerów. Tu klikał skrypt przez automatyzację interfejsu Windows (`Invoke` na `NormalToastView`), bez ruszania myszy. Baner ma okno „Nowe powiadomienie” procesu `ShellExperienceHost`; `EnumWindows` go nie zwraca, trzeba użyć `FindWindowEx`.
- `BC_UI_KEYS` otwiera na końcu systemowe okno wyboru folderu. Trzeba je zamknąć. Próba dopisuje jeden wiersz do historii PowerShella; usunięto go.
- `BC_UI_EDIT` uruchomiono z `BC_UI_WINDOW=1440x900 BC_UI_FILES_WIDTH=700`.

## Sprawdzenie kodu

Na tym komputerze przeszły `cargo fmt`, Clippy z `-D warnings` i testy dla `bc-ui` (87) i `bc-app` (33). Testów całego projektu nie uruchomiono.

## Nie sprawdzono

- Powiadomienia pod identyfikatorem `velopack.better-code` z ikoną zainstalowanej aplikacji: wymagałoby zapisu w jej wpisie rejestru.
- Kliknięcia powiadomienia w centrum powiadomień i kliknięcia prawdziwą myszą.
- Prawdziwej klawiatury: skróty wysyłała sama próba.
- Trybu „Nie przeszkadzać”, wyłączonych powiadomień w systemie i skalowania innego niż 100%.
- Prawdziwych agentów.
