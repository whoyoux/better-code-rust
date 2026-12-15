# Wbudowane motywy z VS Code (SET-09b)

15 grudnia 2026 r., MacBook Air M1 (16 GB), macOS 27.2 arm64, prawdziwe okno, katalogi tymczasowe.

Wbudowano 10 motywów. Ciemne: Dark Modern, One Dark Pro, Dracula, GitHub Dark, Catppuccin Mocha, Tokyo Night, Nord. Jasne: Light Modern, GitHub Light, Catppuccin Latte. Wszystkie są na licencji MIT. Oryginały, źródła, rewizje i sumy SHA-256 opisuje [lista](../../crates/bc-theme/themes/vscode/README.md), a teksty licencji są w [LICENSES.txt](../../crates/bc-theme/themes/vscode/LICENSES.txt). Paczka wydania zawiera je jako `LICENSE-Themes.txt`.

Motywy powstają tym samym importem co plik użytkownika. Test `crates/bc-theme/tests/builtin.rs` pilnuje, że zapisany wynik zgadza się z oryginałem, każdy motyw da się wybrać i rozszerzyć, a tekst ma wymagany kontrast.

| Próba | Wynik |
|---|---|
| Każdy motyw: rozmowa z blokami kodu, edytor, różnice (20 zrzutów, angielski i polski) | Czytelne |
| Lista motywów w Ustawieniach, jasna po polsku i ciemna po angielsku | Karta z podglądem kolorów, nazwą i trybem |
| Wybór Draculi i ponowne uruchomienie | Motyw zostaje |

Słabszy kontrast wynika z wyborów autorów: zielone teksty w Catppuccin Latte (2,75:1) oraz komentarze i numery wierszy w Nord i Tokyo Night.

Nie sprawdzono: wyglądu na Windows oraz pliku `LICENSE-Themes.txt` w gotowej paczce (sprawdza go test pakowania, a paczkę próba po wydaniu).
