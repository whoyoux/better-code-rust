# DSK-03g · aktualizacja na macOS i Linuksie

## Jak powtórzyć próbę

Wymagane są narzędzia z [README](../../README.md#budowanie-w-trybie-release),
`vpk` 1.2.161 i jedna wersja paczek w `dist/`. Ustaw osobne, tymczasowe
`BETTER_CODE_DATA_DIR` i `BETTER_CODE_AGENTS_DIR`. Uruchom
`cargo xtask release --velopack`, a potem skrypt właściwy dla systemu.

- [macOS](../../scripts/tests/velopack-macos.sh) tworzy testową aplikację
  0.0.1 z krótkim programem w C i rzeczywistym UpdateMac. Sprawdza, że
  przed wyjściem programu pozostaje stara wersja. Po wyjściu sprawdza
  oba podpisy, uprawnienia do wykonania, dowiązanie `sq.version` i porównuje
  całą aplikację z kopią z ZIP-a.
- [Linux](../../scripts/tests/velopack-linux.sh) pakuje `sleep` jako AppImage
  0.0.1. Uruchamia program i UpdateNix z rozpakowanego obrazu bez FUSE.
  Porównuje plik przed wyjściem procesu ze starą wersją, po wyjściu z nowym
  AppImage z `dist/`. Sprawdza też pliki wykonywalne oraz kanał w nowym obrazie.

Skrypty używają `--waitPid --silent --norestart` i prywatnego katalogu
tymczasowego. Nie tworzą tagu ani wydania. Osobny test Rust
`unix_installer_hands_off_verified_updates_and_offline_rollbacks` sprawdza
wybór wersji w SDK, kopię zweryfikowanej paczki i argumenty przekazane
atrapie instalatora przy aktualizacji i powrocie.

## MacBook, 15 grudnia 2026 r. · `ed08ea8`

macOS 27.2.1, Apple Silicon arm64, GPUI/Metal, bez sesji dostawców.
Wcześniejsza próba UpdateMac 1.4.0 → 1.4.1 na minimalnej aplikacji powiodła się.
Powtórzono próbę z 0.0.1 do pełnej lokalnej kompilacji Better Code 0.3.0
z DSK-03g. Numer pochodzi z workspace. Opublikowane v0.3.0 nie zawiera tych zmian.

- Podpis ad hoc, kontrola ZIP-a i pełnej paczki, trzy sumy SHA-256,
  oczekiwanie na wyjście i zgodność z ZIP-em po podmianie przeszły.
- Wywołanie `--veloapp-updated` w rozpakowanej aplikacji zakończyło się
  przed GPUI i utworzyło katalog `velopack` z uprawnieniami 0700.
- Osobno uruchomiono GPUI z danymi testowymi, obejrzano zrzut karty zgody.
  Po wyjściu nie było WAL ani SHM, `integrity_check` zwróciło `ok`,
  a `foreign_key_check` nie zwróciło wierszy.

### Dwie pełne wersje Better Code na macOS

Z tymczasowej kopii źródeł zbudowano 1.4.0 i 1.4.1 przez `xtask release --velopack`.
W kopii podmieniono zaufany klucz na jednorazowy Ed25519, włączono serwer
HTTP na 127.0.0.1 z zachowaniem pobierania paczki do odzyskiwania, wyłączono
odczyt kluczy dostawców i dodano wywołanie sprawdzenia aktualizacji oraz
zamknięcie GPUI po 8 sekundach. Każdy przebieg miał osobne katalogi danych
i adapterów oraz syntetyczną zakończoną turę w SQLite. Bez rzeczywistego ACP.
Instalator, wybór wersji w SDK, zamykanie bazy i odzyskiwanie działały jak
w sprawdzanej rewizji.

1. Wersja 1.4.0 pobrała manifesty, podpisy, indeksy i pełne paczki obu wersji.
   Po zamknięciu GPUI porównano sumy bazy i kopii ze znacznikiem próby.
   UpdateMac zainstalował 1.4.1. Po wyłączeniu serwera ręcznie uruchomiono
   nową wersję. Pierwsza klatka potwierdziła migrację. Zniknęły znacznik
   i próbna baza, zachowały się dane tury, kontrole SQLite przeszły.
2. Po drugiej instalacji 1.4.1 utworzono katalog w miejscu `update-trial.db`,
   aby wymusić dwa błędy otwarcia kopii. Licznik `starts` wyniósł kolejno
   1 i 2, SHA-256 oryginału się nie zmieniło. Usunięto przeszkodę.
   Trzeci start bez serwera przywrócił przez UpdateMac podpisaną testowo
   1.4.0 i utworzył `blocked-v1.4.1`. Sprawdzono podpis aplikacji,
   zachowanie tury i spójność SQLite. Kopia 1.4.0 kończyła pracę przed
   otwarciem danych, jeśli LaunchServices nie przekazało izolowanego
   środowiska. Weryfikację powrotu wykonano w profilu próbnym.

## GitHub Actions, 15 grudnia 2026 r. · `e2f4844`

[Release builds](https://github.com/whoyoux/better-code-rust/actions/runs/49496211269)
przeszło na macOS 15, Ubuntu 24.04 i Windows 2025. Na Ubuntu UpdateNix,
a na macOS UpdateMac poczekały na wyjście małego programu testowego
i zainstalowały paczkę z `dist/`. Pierwszy przebieg (`ed08ea8`) nie
spakował macOS, bo `vpk` nie znajdował .NET bez `DOTNET_ROOT`.

Pobrany komplet trzech platform przeszedł kontrolę plików i sum SHA-256
z workflow wydania. `xtask update-manifest` utworzył z niego manifest
podpisany kluczem testowym. Aplikacja macOS miała poprawny podpis ad hoc.

## Granice próby

Próby lokalne nie obejmują produkcyjnego GitHuba, faktycznego konta ACP
ani przejęcia profilu po automatycznym restarcie przez LaunchServices.
Próbę obu wersji z GPUI, zamontowanym AppImage i odzyskiwaniem offline
na Linuksie opisuje [DSK-03i](dsk-03i.md). Podpis Developer ID, notaryzacja i Gatekeeper
dla nowej paczki wymagają osobnego przebiegu podpisywania.
Weryfikacja wydania v0.3.0 ich nie pokrywa.
