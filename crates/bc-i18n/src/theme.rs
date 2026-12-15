//! Texts of `bc-theme`.

messages! {

    // json.rs
    invalid_json(line, column, error) => {
        en: "Invalid JSON in line {line}, column {column}: {error}",
        pl: "Błędny JSON w wierszu {line}, kolumnie {column}: {error}",
    }
    duplicate_key(key) => { en: "duplicate key \"{key}\"", pl: "powtórzony klucz \"{key}\"" }

    // vscode.rs
    not_a_vscode_theme => {
        en: "This is not a VS Code color theme: the file has no \"colors\" and no \"tokenColors\".",
        pl: "To nie jest motyw kolorów VS Code: plik nie ma pól \"colors\" ani \"tokenColors\".",
    }
    token_colors_in_a_file => {
        en: "The code colors of this theme are in a separate .tmTheme file, which cannot be loaded.",
        pl: "Kolory kodu tego motywu są w osobnym pliku .tmTheme, którego nie da się wczytać.",
    }

    // store.rs
    duplicate_id(id, files) => {
        en: "The identifier \"{id}\" is repeated in: {files}.",
        pl: "Identyfikator \"{id}\" powtarza się w: {files}.",
    }
    theme_unavailable(id) => {
        en: "The theme \"{id}\" is not available.",
        pl: "Motyw \"{id}\" jest niedostępny.",
    }
    palette_kept(other) => {
        en: "The previous palette was kept. You can choose \"{other}\".",
        pl: "Zachowano poprzednią paletę. Można wybrać \"{other}\".",
    }
    wrong_mode(id, kept) => {
        en: "The theme \"{id}\" does not fit this mode (light/dark). {kept}",
        pl: "Motyw \"{id}\" nie pasuje do tego trybu (jasny/ciemny). {kept}",
    }
    cycle(ids) => { en: "Inheritance cycle: {ids}.", pl: "Cykl dziedziczenia: {ids}." }
    broken_base(base) => {
        en: "The base \"{base}\" has errors.",
        pl: "Baza \"{base}\" zawiera błędy.",
    }
    missing_base(base) => { en: "The base \"{base}\" is missing.", pl: "Brak bazy \"{base}\"." }

    // theme.rs
    missing_field => { en: "Missing field.", pl: "Brak pola." }
    unsupported_version(v, expected) => {
        en: "Unsupported version {v}; expected {expected}.",
        pl: "Nieobsługiwana wersja {v}; oczekiwano {expected}.",
    }
    unknown_field => { en: "Unknown field.", pl: "Nieznane pole." }
    invalid_id => {
        en: "An identifier has 1–64 characters a–z, 0–9, \".\", \"_\" or \"-\", starts with a letter or digit and must not start with \"builtin.\".",
        pl: "Identyfikator ma 1–64 znaki a–z, 0–9, \".\", \"_\" lub \"-\", zaczyna się literą lub cyfrą i nie może zaczynać się od \"builtin.\".",
    }
    invalid_name(max) => {
        en: "A name has 1–{max} characters and no control characters.",
        pl: "Nazwa ma 1–{max} znaków bez znaków sterujących.",
    }
    object_expected => { en: "Expected a JSON object.", pl: "Oczekiwano obiektu JSON." }
    text_expected => { en: "Expected text.", pl: "Oczekiwano tekstu." }
    unknown_token => { en: "Unknown token.", pl: "Nieznany token." }
    invalid_color(value) => {
        en: "Invalid color {value}; use #RGB, #RGBA, #RRGGBB or #RRGGBBAA.",
        pl: "Błędny kolor {value}; użyj #RGB, #RGBA, #RRGGBB lub #RRGGBBAA.",
    }
    invalid_font(max) => {
        en: "A font name has 1–{max} characters.",
        pl: "Nazwa czcionki ma 1–{max} znaków.",
    }
    font_expected => { en: "Expected a font name.", pl: "Oczekiwano nazwy czcionki." }
    size_out_of_range(number, min, max) => {
        en: "The size {number} is outside the range {min}–{max}.",
        pl: "Rozmiar {number} poza zakresem {min}–{max}.",
    }
    number_expected => { en: "Expected a number.", pl: "Oczekiwano liczby." }
}
