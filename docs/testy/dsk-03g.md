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

## MacBook, 15 grudnia 2026 r.

macOS 27.2.1, Apple Silicon arm64, GPUI/Metal, bez sesji dostawców.
Wcześniejsza próba UpdateMac 1.4.0 → 1.4.1 na minimalnej aplikacji powiodła się.
Powtórzono próbę z 0.0.1 do pełnego lokalnego buildu Better Code 0.3.0
z DSK-03g. Numer pochodzi z workspace. Opublikowane v0.3.0 nie zawiera tych zmian.

- Podpis ad hoc, kontrola ZIP-a i pełnej paczki, trzy sumy SHA-256,
  oczekiwanie na wyjście i zgodność z ZIP-em po podmianie przeszły.
- Wywołanie `--veloapp-updated` w rozpakowanej aplikacji zakończyło się
  przed GPUI i utworzyło katalog `velopack` z uprawnieniami 0700.
- Osobno uruchomiono GPUI z danymi testowymi, obejrzano zrzut karty zgody.
  Po wyjściu nie było WAL ani SHM, `integrity_check` zwróciło `ok`,
  a `foreign_key_check` nie zwróciło wierszy.

## Granice próby

Test podmiany nie obejmuje pobierania z GitHuba, ponownego uruchomienia
ani awarii dwóch kolejnych startów w rzeczywistych instalacjach. Do pełnej
próby M0d pozostaje przejście między dwiema wersjami Better Code z testowym
podpisem manifestu, historią SQLite i odzyskaniem offline na obu pulpitach.
Na Linuksie potrzebny jest również start zamontowanego AppImage.
Podpis Developer ID, notaryzacja i Gatekeeper dla nowej paczki wymagają
osobnego przebiegu podpisywania. Weryfikacja wydania v0.3.0 ich nie pokrywa.
