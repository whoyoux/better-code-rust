# Praca nad Better Code Rust

**Zanim zaczniesz, przeczytaj [proces pracy](docs/PROCES-PRACY.md).** Agent, z którym rozmawia właściciel, jest koordynatorem: sprawdza stan prac, wybiera wolne zadania, oznacza je jako „W toku”, zleca je subagentom z dobranym modelem i poziomem rozumowania, przegląda i scala wyniki, uruchamia pełne sprawdzenie, commituje każde zadanie od razu, zapisuje stan prac, wypycha na `main` i czeka na zielone CI. Odpowiada właścicielowi po polsku.

Punktem startowym jest [stan prac](docs/STAN-PRAC.md). Zawiera wykonane etapy, decyzje, wyniki prób i [zadania do przekazania](docs/STAN-PRAC.md#zadania-do-przekazania-równolegle). [Plan architektury](docs/T3-FUNKCJE-I-ARCHITEKTURA-RUST.md) opisuje zakres funkcji i kryteria odbioru.

- Przy pracy równoległej oznacz przejęte zadanie, właściciela i gałąź. Uzgodnij zmiany we wspólnych plikach z osobą integrującą. Jeśli prowadzisz tylko część zadania, przekaż jej wyniki do wspólnego wpisu.
- Po zakończeniu etapu zaktualizuj właściwy wpis w stanie prac. Podaj zakres, rewizję kodu, wykonane testy, ograniczenia i następny krok. Oddziel test na urządzeniu od kompilacji i testów CI.
- Aplikacja ma dwa języki: angielski (domyślny) i polski. Każdy tekst widoczny dla użytkownika dodawaj do katalogu w `crates/bc-i18n/src/` od razu w obu językach i używaj przez `use bc_i18n::<moduł> as t;`. Brak jednego języka zatrzymuje kompilację, a polski tekst poza katalogiem lub nieużywany wpis odrzuca test `crates/bc-i18n/tests/sources.rs`.
- Polecenia budowania i sprawdzania opisuje [README](README.md). Pakowanie i podpisywanie obsługuje `cargo xtask`. Do prób z agentami używaj wydzielonych katalogów danych. Zachowaj poufność danych kont i kluczy.
