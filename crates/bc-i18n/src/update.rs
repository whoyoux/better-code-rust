//! Texts of `bc-update`.

messages! {
    signature_mismatch => {
        en: "manifest signature did not match any trusted key",
        pl: "podpis manifestu nie pasuje do żadnego zaufanego klucza",
    }
    invalid_manifest => {
        en: "invalid update-v1.json",
        pl: "nieprawidłowy plik update-v1.json",
    }
    release_mismatch => {
        en: "manifest belongs to a different product or release",
        pl: "manifest dotyczy innego produktu lub wydania",
    }
    not_stable => {
        en: "release is not stable",
        pl: "wydanie nie jest stabilne",
    }
    not_newer => {
        en: "release is not newer than the installed version",
        pl: "wydanie nie jest nowsze niż zainstalowana wersja",
    }
    no_package => {
        en: "no package for this platform and installation",
        pl: "brak paczki dla tej platformy i instalacji",
    }
    file_mismatch => {
        en: "file name, size or SHA-256 differs from the signed manifest",
        pl: "nazwa, rozmiar lub SHA-256 pliku różni się od podpisanego manifestu",
    }
    index_mismatch => {
        en: "the installer index does not list exactly the signed package",
        pl: "indeks instalatora nie zawiera dokładnie podpisanej paczki",
    }
}
