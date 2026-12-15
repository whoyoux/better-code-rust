# Pierwszy start i pierwsza wiadomość

15 grudnia 2026 r., GPT Astra, kod `ab4ada0`. MacBook Air, macOS 27.2.1, arm64, GPUI / Metal. Bez kont i bez uruchamiania Codexa.

## Na Macu

Pełne sprawdzenie z rozdziału 4 procesu pracy przeszło, w tym Clippy ze wszystkimi funkcjami, testy workspace, przykładu instalatora i pakowania oraz kompilacja z trybem wizualnym. Obejrzano osiem zrzutów 1100 × 850 (wybór dostawcy i potwierdzenie Kilo Code, angielski i polski, jasny i ciemny motyw). Na ekranie potwierdzenia widać adres, sumę, wydawcę, wersję, rozmiar i link do warunków. Folder i ewentualne polecenie npm rozwija się osobno.

Próba `node scripts/tests/first-start.cjs target/debug/better-code` używa osobnych katalogów danych, konfiguracji i adapterów oraz atrapy magazynu kluczy. Dwa uruchomienia okna GPUI wywołują te same funkcje co przyciski.

1. Pusty profil, wybór Kilo Code, oczekiwanie na plan instalacji. Zamknięcie bez zgody. Katalog agentów pozostaje pusty.
2. Skrypt umieszcza w profilu `mock-acp.cjs` jako już zainstalowany i zalogowany adapter Kilo Code. Aplikacja sprawdza jego stan, wraca do pola pisania z wybranym Kilo Code i wysyła pierwszą wiadomość. Atrapa potwierdza odbiór.

## Granice próby

Pobranie prawdziwych programów bez Node.js sprawdza osobny [test instalacji](prv-12.md). Próba okna nie pobiera programów i nie przechodzi przez prawdziwe logowanie. Dla metod terminalowych użytkownik potwierdza wyświetlone polecenie, przy kilku metodach sam wybiera konto. Dla Codexa sprawdzono jednostkowo wybór metody przeglądarkowej na sztucznych danych. Nie sprawdzono logowania, powrotu z przeglądarki ani rozmowy z modelem na koncie. Nie wykonano ręcznej próby na PC właściciela.

## CI

[GitHub Actions Rust](https://github.com/whoyoux/better-code-rust/actions/runs/49659611919) i [Release builds](https://github.com/whoyoux/better-code-rust/actions/runs/49659611530) przeszły na macOS i Windows. Na Windows x64 w kroku „First message in a clean Windows profile” przeszła też opisana wyżej próba GPUI z atrapą na czystym profilu. Zrzuty z Windows służyły do automatycznego sprawdzenia renderowania. Ocenę wyglądu wykonano na Macu. Nie utworzono wydania.
