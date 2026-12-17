# THR-23: powiadomienia systemowe

17 grudnia 2026 r., MacBook M1, macOS 27.2 arm64, atrapa ACP, wydzielone katalogi danych, bez kont.

## Jak działa

- Powiadomienie pojawia się tylko wtedy, gdy okno jest nieaktywne: agent skończył, przerwał pracę błędem albo czeka na zgodę. Po Stop i przed następną wiadomością z kolejki go nie ma.
- Nowsze powiadomienie tej samej rozmowy zastępuje starsze. Powrót do okna usuwa je wszystkie.
- Kliknięcie otwiera rozmowę. Gdy w oknie czeka pytanie (np. o niezapisany plik), okno tylko wraca na wierzch.
- Treść jest ukryta. Tytuł rozmowy można włączyć w Ustawieniach → Ogólne, bo często jest początkiem wiadomości użytkownika.
- `settings.json`: `notifications.enabled` (domyślnie `true`) i `notifications.chat_titles` (domyślnie `false`), ze zmianą na żywo.
- Windows: aplikacja używa identyfikatora `velopack.better-code`, tego samego co skrót instalatora, więc przycisk na pasku zadań się nie rozdziela. GPUI zapisuje przy nim nazwę aplikacji w rejestrze użytkownika.

## Wyniki

| Próba | Wynik |
|---|---|
| `BC_UI_NOTIFY=post` | okno zminimalizowane, prośba o zgodę i koniec tury w rozmowie, która nie jest otwarta; powrót otwiera ją i usuwa powiadomienie |
| Okno od startu za innym oknem | początkowo uznane za aktywne; poprawione |
| Paczka `.app` z podpisem ad hoc | macOS odmawia powiadomień (`didGrant: 0`), aplikacja działa dalej bez błędu |
| Ustawienia → Ogólne po angielsku i polsku | zrzuty obejrzane |
| Testy jednostkowe | które zdarzenia dają powiadomienie, powrót do rozmowy, odczyt i zapis ustawień |

## Nie sprawdzono

Prawdziwego banera i kliknięcia na macOS: wymagają paczki z Developer ID i zgody użytkownika w systemie. Baner i kliknięcie na Windows sprawdziła później [WIN-03](windows-03.md).
