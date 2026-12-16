# Serwery języków w edytorze

Decyzja do zadania PNL-16, 16 grudnia 2026 r. Edytor bierze typy, błędy, definicje i propozycje z serwera języka, czyli osobnego programu, z którym rozmawia protokołem LSP.

## Wybór dla TypeScriptu: natywny TypeScript 7.0.2

Better Code pobiera po zgodzie użytkownika oficjalne wydanie [TypeScript 7.0.2](https://github.com/microsoft/TypeScript/releases/tag/v7.0.2) firmy Microsoft i uruchamia `lib/tsc --lsp --stdio`. Powody:

1. Nie wymaga Node.js. To warunek właściciela. Pozostałe dwa serwery są programami Node.js.
2. Jest jednym plikiem wykonywalnym od wydawcy języka, z podpisem Microsoftu na macOS.
3. Zużywa około 3,5 razy mniej pamięci i pierwszy typ podaje 5 razy szybciej.
4. Nie uruchamia kodu projektu (patrz „Zaufanie”).

Pomiar na MacBooku z M1, repozytorium zod (481 plików `.ts`, około 103 tys. wierszy), wspólny skrypt dla wszystkich serwerów:

| Serwer | Licencja | Node.js | Uruchomienie | Pierwszy typ | Pamięć |
|---|---|---|---|---|---|
| **TypeScript 7.0.2** | Apache-2.0 | nie | 11 ms | 58 ms | 250 MB, 1 proces |
| @vtsls/language-server 0.3.0 | MIT | 18 lub nowszy | 81 ms | 363 ms | 921 MB, 4 procesy |
| typescript-language-server 6.1.0 | Apache-2.0 | 22.22.2 lub nowszy | 75 ms | 275 ms | 892 MB, 4 procesy |

Archiwum TypeScriptu 7 ma około 9 MB, a po rozpakowaniu 27 MB. Jest gotowe dla macOS ARM64 i x64 oraz Windows x64 i ARM64. Rozmiar i SHA-256 każdego pliku są zapisane w [`native.rs`](../crates/bc-platform/src/native.rs). Pliki z GitHuba są identyczne z paczkami npm `@typescript/typescript-*`: porównano SHA-256 czterech pobranych paczek.

Wersji 7.1 nie wybrano, bo w dniu decyzji była wydaniem próbnym (7.1.1 RC).

### Ograniczenia

- Serwer sam obserwuje pliki na macOS i Windows. Na Linuksie tego nie sprawdzano i nie ma tam wpisanego archiwum, więc podpowiedzi są ukryte.
- Wtyczki z `tsconfig.json` (`compilerOptions.plugins`, np. dla Vue) nie działają. Dla nas to zaleta bezpieczeństwa.
- Używana jest wersja TypeScriptu aplikacji, a nie wersja z `node_modules` projektu. Drobne różnice w błędach względem budowania projektu są możliwe.

## Zaufanie

- Serwer tylko czyta projekt. W źródłach wersji 7.0.2 (`internal/project`, `internal/lsp`, `internal/ls`, `internal/api`) nie znaleziono ładowania wtyczek, więc pytanie o zaufanie projektowi nie jest potrzebne. Serwer innego języka, który wykonuje kod projektu, musi najpierw o nie zapytać (plan §6.7).
- TypeScript domyślnie sam pobiera paczki z typami przez `npm install`. Wyłączamy to w ustawieniach. Dodatkowo `PATH` serwera zawiera tylko jego własny folder, więc nie ma czym uruchomić npm.
- Serwer dostaje wybrane zmienne środowiska, bez kluczy użytkownika.
- Zmian w plikach na prośbę serwera (`workspace/applyEdit`) nie wykonujemy.

## Jak to działa

- [`bc-engine/src/language.rs`](../crates/bc-engine/src/language.rs): typy wspólne i port `Languages`. Wiadomości mają typy z `lsp-types`, tej samej biblioteki, której używa GPUI Kit.
- [`bc-platform/src/lsp/`](../crates/bc-platform/src/lsp/): lista serwerów, instalacja, proces i rozmowa. Jedno zadanie pilnuje kolejności, odrzuca odpowiedzi o starszym tekście i kończy proces.
- [`bc-ui/src/hints.rs`](../crates/bc-ui/src/hints.rs): podpowiedzi w edytorze. LSP liczy kolumny w jednostkach UTF-16, GPUI Kit w znakach, a tekst w bajtach. Przeliczają to tylko `offset` i `position`.
- [`bc-ui/src/hints/`](../crates/bc-ui/src/hints): `complete.rs` (propozycje i import), `signature.rs` (argumenty), `usages.rs` (użycia), `change.rs` (poprawki i zmiana nazwy z podglądem).
- [`bc-engine/src/files.rs`](../crates/bc-engine/src/files.rs): `replace_all` zapisuje zmianę w wielu plikach w całości albo wcale.
- [`bc-ui/src/languages.rs`](../crates/bc-ui/src/languages.rs): Ustawienia → Kod.

Serwer uruchamia się po otwarciu pliku, który czyta, jeden na projekt. Kończy się, gdy panel plików jest ukryty, pokazuje inny folder albo aplikacja się zamyka. Po awarii wraca najwyżej 3 razy w ciągu 5 minut. Potem edytor pokazuje przyczynę i przycisk ponowienia, a edycja działa dalej.

## Kolejny język (PNL-16c)

1. Sprawdź, czy serwer nie wykonuje kodu projektu i niczego sam nie pobiera.
2. Dodaj archiwum z sumami do `native.rs` i wpis do `SERVERS` w `bc-platform/src/lsp/mod.rs`.
3. Dodaj próbę do `crates/bc-app/examples/language_probe.rs`.
