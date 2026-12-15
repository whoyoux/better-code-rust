# Instalacja bez Node.js po potwierdzeniu listy plików

15 grudnia 2026 r., kod `00fd149` (Claude Opus). MacBook Air, macOS 27.2.1, arm64, GPUI / Metal. Katalogi tymczasowe. Bez kont i bez uruchamiania Codexa.

- Na Macu sprawdzono instalację oficjalnych programów Claude i Kilo Code, ich start bez Node.js w PATH i stan bez logowania. Pełny dysk podczas pobierania i rozpakowania oraz wyłączona sieć dały komunikaty z możliwością ponowienia. Obejrzano ekran instalacji po polsku i angielsku, w jasnym i ciemnym motywie.
- Testy lokalne z serwerem HTTP obejmują złą sumę i kolejną próbę, wznowienie, anulowanie, nadmiarowe dane, ścieżki poza katalogiem, dowiązania i brak programu. Pełne sprawdzenie z procesu pracy przeszło. Biblioteka zip (MIT) była już w Cargo.lock.
- [Rust](https://github.com/whoyoux/better-code-rust/actions/runs/49655632573) na macOS i Windows przeszedł. Skrypt `scripts/tests/without-node.sh` instaluje i sprawdza oba programy w pustym profilu. Do rozmowy i wznowienia podstawia natywną atrapę ACP w miejsce Kilo Code, żeby również test nie wymagał Node.js.
- Nie sprawdzono logowania na koncie, odpowiedzi prawdziwego modelu ani okna na fizycznym PC. Dla Codexa obejrzano makietę. Instalator Node.js uruchamia sam użytkownik. Pobieranie archiwów nie obsługuje proxy.
- [Release builds](https://github.com/whoyoux/better-code-rust/actions/runs/49655632596) zakończone powodzeniem na macOS i Windows.
