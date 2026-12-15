# CMP-07b · kolejka wiadomości w prawdziwym oknie

Próba z 15 grudnia 2026 r. Kod aplikacji z `5d070ab` w kompilacji debug, skrypt z `b705661`.
Wiadomości wpisywano klawiaturą, a przyciski klikano myszą przez zdarzenia
systemowe, bez wywoływania metod aplikacji. Jedyny agent to
[atrapa ACP](../../scripts/tests/mock-acp.cjs) w osobnym katalogu danych.
Zapisuje każdą otrzymaną wiadomość i kończy turę na sygnał skryptu.

| System | Wynik |
|---|---|
| macOS 27.2 arm64, MacBook Air M1 | Przeszło |
| Windows Server 2025 x86_64, pulpit GitHub Actions ([przebieg](https://github.com/whoyoux/better-code-rust/actions/runs/49533414503)) | Przeszło |
| Ubuntu 24.04 x86_64, X11 (Xvfb) i Openbox, ten sam przebieg | Przeszło |

## Sprawdzone na każdym systemie

1. **W trakcie tury:** dodanie trzech wiadomości, zmiana drugiej, usunięcie trzeciej.
   Do końca tury agent nie dostał żadnej, potem dwie w kolejności i po zmianie.
2. **Stop:** kolejka wstrzymana, kolejna wiadomość na jej końcu, „Wznów” wysyła obie.
   Najechanie na znak pauzy w pasku bocznym pokazuje powód.
3. **Zabity agent:** kolejka wstrzymana, „Wznów” otwiera sesję na nowo. Przerwana wiadomość nie idzie drugi raz.
4. **Aplikacja zabita w trakcie tury:** po restarcie tura jest przerwana, a reszta czeka na „Wznów”.
5. **Spóźniona zmiana:** agent dostał pierwotny tekst, a zmiana przeszła do pola wiadomości
   przyciskiem „Przenieś do pola wiadomości”.
6. **Aplikacja zabita przy przejściu** do następnej wiadomości: 20 razy, od 0 do 29 ms po sygnale końca tury.

Każda wiadomość z kolejki była po zabiciu dokładnie w jednym miejscu: w historii
albo w kolejce. Agent nie dostał żadnej dwa razy, także po wznowieniu.

| Zabicia przy przejściu, po 60 wiadomości | Czekały w kolejce | Zdjęte z kolejki | W tym nie dotarły do agenta |
|---|---|---|---|
| macOS | 11 | 49 | 0 |
| Windows | 24 | 36 | 1 |
| Linux | 16 | 44 | 0 |

Wiadomość zdjęta z kolejki tuż przed zabiciem może nie dotrzeć do agenta. Zostaje
w historii jako „Przerwano… Wiadomość nie zostanie wysłana ponownie”. To
świadomy wybór: aplikacja nie wie, czy agent ją dostał, więc nie ryzykuje powtórki.

## Jak powtórzyć

```sh
cargo build --locked -p bc-app
node scripts/tests/queue-desktop.cjs target/debug/better-code WYNIKI
```

Node 22.13 lub nowszy. Na macOS terminal potrzebuje uprawnień Dostępność i Nagrywanie
ekranu, a kursor na chwilę się rusza. Na Linuksie potrzebne są pakiety z workflowu.
Na Windows i Linuksie uruchamia to ręczny workflow
[Queue trial](../../.github/workflows/queue-trial.yml).

## Granice próby

- Bez prawdziwych agentów, zwykłego Windows 11, Waylanda, GNOME i KDE.
- Zabity był proces, nie system: utraty zasilania nie sprawdzono.
- Tekst wpisany, ale zabity w chwili naciskania Enter, przed zapisem w bazie, nie był sprawdzany.
- Przyciski kolejki sprawdzono myszą. Dojścia do nich samą klawiaturą nie sprawdzono.
