# PRV-07c · klucz Kilo Gateway

Próba z 14 grudnia 2026 r. na MacBooku Air M1, macOS 27.2.1 arm64, Node.js 26.15.0. Profil „Kilo Code” uruchamia `@kilocode/cli` 7.8.32 przez `acp --pure`. Pakiet zainstalowano z [pliku blokady](../../scripts/agents/kilo/package-lock.json) przez `npm ci --ignore-scripts`. Badany [tag v7.8.32](https://github.com/Kilo-Org/kilocode/tree/2aa002cc0ab69d89f591f8174631152efa720877) odpowiada rewizji `2aa002c`. Kod Better Code sprawdzano podczas integracji po `48ee926`.

## Wybór sposobu przekazania

[Adapter](https://github.com/Kilo-Org/kilocode/blob/v7.8.32/packages/opencode/src/kilocode/provider/catalog.ts#L6-L12) wybiera kolejno `KILO_API_KEY`, logowanie CLI (OAuth lub klucz), `kilocodeToken` oraz `apiKey` z konfiguracji dostawcy. Better Code przekazuje `provider.kilo.options.apiKey` przez [KILO_CONFIG_CONTENT](https://github.com/Kilo-Org/kilocode/blob/v7.8.32/packages/opencode/src/config/config.ts#L901-L921). W tej sesji usuwa odziedziczone `KILO_API_KEY`. **Zapisane logowanie CLI ma pierwszeństwo.** Stan „Klucz zapisany” potwierdza obecność klucza w magazynie systemowym. Nie potwierdza, czym dostawca rozliczy konkretne żądanie.

[Filtr środowiska](https://github.com/Kilo-Org/kilocode/blob/v7.8.32/packages/opencode/src/kilocode/process/env.ts) usuwa konfigurację przekazaną w ten sposób, ale zostawia `KILO_API_KEY` i inne dowolne zmienne, do których można odwołać się przez `{env:...}`. Filtr stosują [narzędzie powłoki](https://github.com/Kilo-Org/kilocode/blob/v7.8.32/packages/opencode/src/tool/shell.ts#L537-L544) i [lokalne serwery MCP](https://github.com/Kilo-Org/kilocode/blob/v7.8.32/packages/opencode/src/mcp/index.ts#L454-L466). Dlatego klucz jest dostępny wyłącznie dla sprawdzonej wersji adaptera. Przed zmianą wersji trzeba powtórzyć próby.

Better Code ustawia [KILO_DISABLE_PROJECT_CONFIG](https://github.com/Kilo-Org/kilocode/blob/v7.8.32/packages/opencode/src/config/config.ts#L784-L810) i adres `https://api.kilo.ai/api/openrouter`. To [ścieżka obsługiwana przez SDK](https://github.com/Kilo-Org/kilocode/blob/v7.8.32/packages/kilo-gateway/src/api/url.ts#L13-L24), dla której [adapter nie dopisuje ponownie przyrostka](https://github.com/Kilo-Org/kilocode/blob/v7.8.32/packages/opencode/src/provider/models.ts#L26-L37). Publiczne żądanie GET bez klucza do [katalogu modeli](https://api.kilo.ai/api/openrouter/models) zwróciło HTTP 200 i 469 wpisów. Klucze z prefiksem URL są odrzucane, bo [SDK pozwala im zmienić adres](https://github.com/Kilo-Org/kilocode/blob/v7.8.32/packages/kilo-gateway/src/auth/token.ts#L5-L17).

## Wyniki

Każdy proces ACP dostał pusty profil domowy, oddzielne katalogi XDG, dane i adaptery oraz losowy fikcyjny klucz. Sandbox pozwalał łączyć się jedynie z lokalną atrapą HTTP. Po `initialize` i `session/new` atrapa porównywała nagłówek Bearer w pamięci, bez zapisywania wartości. Próby zakończono po żądaniu katalogu modeli.

- Nagłówek był zgodny dla `KILO_API_KEY`, konfiguracji z polem `apiKey` i konfiguracji z odwołaniem do zmiennej. Dla `KILOCODE_API_KEY` go zabrakło. W przechwyconym wyjściu adaptera nie było klucza.
- Próba kontrolna bez wymuszenia adresu pokazała, że projekt może zmienić adres katalogu. Z wyłączoną konfiguracją projektu żądanie trafiło do domyślnej trasy atrapy. Oddzielnie sprawdzono wymuszony adres z końcówką `/api/openrouter/models`.
- Lokalny proces MCP uruchomiony przez adapter nie dostał `KILO_CONFIG_CONTENT` ani `KILO_API_KEY`. Powłoka uruchomiona z wynikiem funkcji `model()` z tego tagu potwierdziła brak obu zmiennych. Nie wywoływano narzędzia powłoki przez model.
- Testy `bc-engine` i `bc-platform` przeszły na macOS, łącznie 74. Clippy dla obu pakietów z `-D warnings` i formatowanie zmienionych plików przeszły. Testy obejmują wersję adaptera, rozdzielenie środowisk, odrzucenie przekierowania i ochronę przed podstawianiem zmiennych i plików w kluczu.

Nie używano kont ani prawdziwych kluczy. Pierwszeństwo logowania ustalono z kodu. Nie sprawdzono płatnego zapytania, Windows ani Linuksa na urządzeniu.
