# M0a i M0b na Linuksie X11 i Wayland · 13 grudnia 2026

Próba w CI (zadanie „Rust on ubuntu-24.04”, przebieg [49100069154](https://github.com/whoyoux/better-code-rust/actions/runs/49100069154)) dla rewizji `5011630`. Ubuntu 24.04, jądro 7.0.0-1020-azure, x86_64, Node 22.23.5, kompilacja debug z `bc-ui/visual-test`. Renderowanie programowe przez Mesa (bez GPU). Skrypt: [`scripts/tests/linux-desktop.sh`](../../scripts/tests/linux-desktop.sh).

Profil tymczasowy: `BETTER_CODE_DATA_DIR`, `BETTER_CODE_AGENTS_DIR` i `XDG_RUNTIME_DIR` w `mktemp -d`. Jedynym adapterem jest lokalna atrapa ACP [`mock-acp.cjs`](../../scripts/tests/mock-acp.cjs) podstawiona w miejsce Kilo. Nie używa sieci ani kont, a brak atrapy nie może przełączyć testu na prawdziwe konto.

| Backend | Okno | Wybór modelu | Odpowiedź | Stop | Wznowienie |
|---|---|---|---|---|---|
| X11 (Xvfb 1280×900) | GPUI na natywnym X11, okno 1120×750 | Katalog ACP przed pierwszym promptem, 2 modele, wybrano `deep` | `session/prompt` + tekst + `end_turn` | `session/cancel` → `cancelled` | `session/load` z wcześniejszym kontekstem |
| Wayland (Weston 13, x11-backend, pixman) | GPUI na natywnym Waylandzie (`DISPLAY` usunięte), okno 1120×750 | jak wyżej | jak wyżej | jak wyżej | jak wyżej |

Aplikacja zapisuje nazwę użytego backendu do `BC_UI_CAPTURE`, a skrypt porównuje ją z oczekiwaną, więc test nie przejdzie po cichu przez XWayland.

Do sprawdzenia na prawdziwym pulpicie: GPU i Vulkan, ikony i integracja z pulpitem, schowek, dekoracje okna na GNOME i KDE, terminal przy logowaniu dostawcy, prawdziwi dostawcy na koncie testowym.
