# M0c · prawdziwi dostawcy i narzędzia na macOS

Próba z 15 grudnia 2026 r. na MacBooku Air M1, macOS 27.2.1, za zgodą właściciela
na konta. Kompilacja debug z `64ee75d`, potem z poprawkami do `2561277`. Wydzielone
katalogi danych i adapterów, adaptery zainstalowane przyciskiem w aplikacji. Okno
obsługiwano prawdziwą myszą i klawiaturą. Raport nie zawiera odpowiedzi agentów ani danych kont.

| | Claude 0.117.1, Haiku 5.5 | Kilo 7.8.32, Solar Mini 4.5 (free) | Codex 2.14.1, 5.6 Luna |
|---|---|---|---|
| Instalacja z ekranu Dostawcy | Tak, po poprawce | Tak, po poprawce | Tak, po poprawce |
| Odpowiedź | Tak | Tak | Nie: limit konta do 19 grudnia, 17:28 |
| Stop w trakcie odpowiedzi | Tak | Tak | Nie sprawdzono |
| Restart, historia i pamięć rozmowy | Tak | Tak | Nie sprawdzono |
| Zapis i edycja: wiersz i różnica na karcie zgody | Tak | Tak | Nie sprawdzono |
| Polecenie: karta zgody i wynik w wierszu | Tak | Karta tak, wyniku nie rozwijano | Nie sprawdzono |
| Logowanie z ekranu Dostawcy | Całe, z wylogowaniem | Otwarty terminal dostawcy | Otwarta przeglądarka i „Anuluj” |

Pliki na dysku odpowiadały zatwierdzonym zmianom. Limit Codex aplikacja pokazała
w rozmowie z datą odnowienia i oznaczyła turę jako przerwaną.

Kilo domyślnie zapisuje pliki bez pytania. Kartę zgody włączył `kilo.json`
w folderze rozmowy z `"permission": {"edit": "ask", "bash": "ask"}`. Claude
pytał w trybie „Manual”.

## Logowanie

Próba używała pustych `CLAUDE_CONFIG_DIR`, `CODEX_HOME` i `XDG_DATA_HOME`, więc
aplikacja widziała trzech niezalogowanych dostawców. Głównych kont nie wylogowano.
Logowanie Claude zatwierdzono w przeglądarce, po ponownym uruchomieniu stan zmienił
się na „Zalogowano”, a „Wyloguj” usunął tylko próbne dane. Logowania Codex i Kilo nie dokończono.

## Znalezione i poprawione błędy

1. **Instalacja adaptera z aplikacji nigdy nie działała** (`3417fbe`). Przycisk od razu
   kończył się komunikatem „Anulowano instalację”. Błąd mają wydania od `v0.2.0` do `v0.3.0`.
2. **„Anuluj” nie przerywał logowania Codex** (`707a53a`). Adapter czekał dalej do
   10 minut, więc otwarta strona mogła jeszcze zalogować. Teraz proces i port znikają.
3. **Logowanie w terminalu pomijało własny katalog konta** (`2e80b84`). Gdy aplikacja
   działała z `CLAUDE_CONFIG_DIR`, `CODEX_HOME` lub `XDG_DATA_HOME`, terminal zalogowałby inne konto.
4. **Zapis pliku w Kilo bez pytania nie miał różnicy**, a nazwą była długa ścieżka (`2561277`).
5. **Zatrzymana odpowiedź pokazywała „0 tok.”** (`2561277`). Adapter nie podaje wtedy zużycia,
   więc aplikacja nic nie pokazuje. Starsze wpisy w historii zostają z zerem.

Błędy 1 i 2 mają testy, które bez poprawki nie przechodzą. Poprawki 4 i 5 też mają testy.
Poprawkę 3 sprawdzono tylko w tej próbie.

## Granice próby

- Codex: narzędzia, Stop i wznowienie czekają na odnowienie limitu.
- Linux z pulpitem i prawdziwymi kontami niesprawdzony. `gnome-terminal` może nie
  przejąć zmiennych polecenia logowania, bo okno otwiera osobny proces.
- Kompilacja debug, nie paczka `.app`. Bez płatnych modeli Kilo i bez klucza API.
