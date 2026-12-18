# PNL-12a · Android na MacBooku Air M1

18 grudnia 2026 r. Baza `1738b79`, [program próbny](pnl-12a-android/) `1dc5ce6`. macOS 27.2.1 (26B131), arm64, 16 GB, `kern.hv_support=1`. Osobny projekt Cargo. Bez kont, ACP, zmian aplikacji, CI i PNL-12c.

**T3 wykrywa AVD. Brak zgody właściciela na bezpośrednią próbę.** Właściciel przyjął [warunki Android SDK](https://developer.android.com/studio/terms) i zezwolił na instalację. Urządzeniem wolno sterować wyłącznie przez panel T3. Panel uruchomił AVD i potwierdził instalację oraz otwarcie APK. Nie uruchamiano `bench.py`. Panel nie udostępnia pomiaru czasu między własnym wywołaniem `sendTouch` a zmianą pikseli w `streamScreenshot`.

| Metryka na AVD | Rust z MMAP | Expo 0.26.1 |
|---|---|---|
| Nowe klatki/s | brak pomiaru | brak pomiaru |
| Dotyk, mediana i p95 | brak pomiaru | brak pomiaru |
| CPU klienta i emulatora | brak pomiaru | brak pomiaru |

**Następny krok.** W panelu T3 pozostaje potwierdzić obraz i dotyk. Wybór modułu pozostaje otwarty. Porównanie Rust i Expo wymaga zmiany decyzji właściciela. Na PC pozostają do sprawdzenia format ścieżki MMAP i koszt odczytu przy WHPX. Nawet pomyślna próba nie rozstrzyga kosztu przekazania klatki do GPUI.

## Próba w panelu T3

T3 uruchomił `BC_PNL12A` jako `emulator-5554`. Polecenia panelu potwierdziły instalację i otwarcie `local.pnl12a.android`. Pierwszy i ponowny odczyt drzewa zgłosiły „Android snapshot helper returned insufficient foreground app content”. Aplikacja rysuje na płótnie. Zrzut z panelu zwrócił „The device hub could not complete the request”. Lista potwierdziła otwartą sesję. Bez potwierdzenia obrazu i reakcji na dotyk. Nie używano innego kanału.

## Instalacja i sprawdzenia lokalne · 18 grudnia

- W nowym katalogu `~/Library/Android/sdk` zainstalowano narzędzia wiersza poleceń 24.0 z przygotowanego archiwum Google. Instalator zapisał akceptację `android-sdk-license`. Zainstalowano Android Emulator 37.3.10, Platform-Tools 37.0.3, Build-Tools 35.0.0, platformę API 35 (rewizja 2) i jeden obraz AOSP `system-images;android-35;default;arm64-v8a` (rewizja 2). Według `df -h` przed instalacją było 36 GiB wolnego miejsca, po sprawdzeniach 32 GiB.
- Utworzono offline nowy AVD `BC_PNL12A` w `~/.android/avd`. Konfiguracja przewiduje 720 × 1280 px, 320 dpi, 2 rdzenie i 2 GiB RAM. Przy pierwszym odczycie `device_list` panel T3 wykrył AVD, ale zgłosił „Unable to locate a Java Runtime”. Dodano dowiązanie `~/Library/Java/JavaVirtualMachines/bc-pnl12a-temurin-21.jdk` do przygotowanego `~/.local/share/bc-pnl12a/jdk`. To jedyny JDK widoczny dla `java_home` użytkownika. Powtórny odczyt w T3 bez błędu zwrócił `hostId=local`, `deviceId=BC_PNL12A`, stan hosta `ready` i `booted=false`.
- Przy zablokowanym dostępie do sieci `python3 fixture.py` zbudował `target/probe.apk` z jednorazowym kluczem. `apksigner verify --verbose` potwierdził podpis v3, a `aapt dump badging` wskazał pakiet `local.pnl12a.android`, aktywność `.Probe`, minimalne API 30 i docelowe 35. `javac -Xlint:deprecation` wskazał jedno ostrzeżenie dotyczące `Window.setDecorFitsSystemWindows` w [Probe.java](pnl-12a-android/Probe.java#L17).
- W [osobnym pakiecie](pnl-12a-android/) z wydzielonymi katalogami `BETTER_CODE_DATA_DIR` i `BETTER_CODE_AGENTS_DIR` przeszły `cargo fmt --check`, `cargo clippy --offline --locked --all-targets -- -D warnings` oraz `cargo test --offline --locked` (2/2). Testy sprawdziły wybór AVD na przykładowych danych i odczyt znacznika z przygotowanej klatki.

## Przygotowanie i próba na atrapie · 17 grudnia, baza `86aa47b`

- W katalogu użytkownika `~/.local/share/bc-pnl12a/` zainstalowano prywatny [Eclipse Temurin](https://adoptium.net/temurin/releases/) 21.0.13.1+2 arm64 (`jdk/Contents/Home`, weryfikacja SHA-256). W `commandline.zip` zapisano archiwum Google `commandlinetools-mac_arm64-17093898_latest.zip` i sprawdzono SHA-1 z [indeksu Google](https://dl.google.com/android/repository/repository2-3.xml). Bez instalowania SDK, obrazu i emulatora. Wolne miejsce według `df -h` przed przygotowaniem 37 GiB, po nim 36 GiB.
- W tym samym katalogu `data` i `agents` dla `BETTER_CODE_DATA_DIR` i `BETTER_CODE_AGENTS_DIR`, `expo` dla kopii modułu używanego przez T3 i serwera scrcpy 4.0 ze sprawdzoną sumą SHA-256. Istniejące programy to Node 26.15.1, FFmpeg 9.0.2 z libx264 i Rust 1.100.1. Bez sudo, zmian powłoki i modyfikacji kopii T3.
- Przeszły `cargo fmt --check`, `cargo clippy --locked --all-targets -- -D warnings`, `cargo test --locked` (2 testy, wybór AVD i odczyt znacznika z kolorem tła), `cargo build --locked`, `node --check expo.mjs` i przygotowanie prywatnej kopii Expo.
- Sprawdzono lokalnie obie ścieżki obrazu na tymczasowej atrapie serwera gRPC, która generowała klatki i zmieniała tło po dotyku. W kopii skryptu Expo podmieniono wykrywanie, sprawdzanie stanu urządzenia i wejście scrcpy na gRPC. Potwierdzono odczyt MMAP oraz obsługę H.264 przez rzeczywisty moduł Expo i dwa procesy FFmpeg. Wyniki czasowe atrapy nie opisują urządzenia. Bez budowy APK, zrzutu, rzeczywistego scrcpy, testu na Windows i okna Better Code. Testy `BC_UI_*` EN/PL nie dotyczą tego programu.

## Co mierzy program

- [Aplikacja Android](pnl-12a-android/Probe.java) przy każdym odrysowaniu przesuwa zielony pasek. Osiem pól na górze koduje numer klatki modulo 256, a dwa skrajne oznaczają wzór kontrolny. Przy dotknięciu tło zmienia się z czarnego na białe lub odwrotnie. Brak uprawnień sieciowych. [Skrypt budowania](pnl-12a-android/fixture.py) generuje jednorazowy klucz APK w katalogu tymczasowym. Przy powtarzaniu użyć tej samej APK albo usunąć poprzednią aplikację próbną z własnego AVD.
- [Rust](pnl-12a-android/src/native.rs) otwiera gRPC na pętli lokalnej. Żąda `RGB888`, 720 × 1280, transportu `MMAP` i udostępnia tymczasowy plik 2 764 800 bajtów. Po powiadomieniu odczytuje całość dwa razy i pomija różniące się odczyty. [Protokół emulatora](https://android.googlesource.com/platform/external/qemu/+/refs/heads/emu-master-dev/android/android-grpc/services/emulator-controller/proto/emulator_controller.proto) nie gwarantuje spójności podczas zapisu. Klient wykonuje kopie, nie stosuje bezpośredniego mapowania GPU. Dotyk przez `sendTouch`, nacisk 1 i 0.
- [Expo](pnl-12a-android/expo.mjs) wywołuje `startGrpcSession` z `vendor/serve-emu` paczki 0.26.1. Ustawienia na podstawie `dist/server/index.mjs` i `vendor/serve-emu/dist` tej paczki. Obraz gRPC RGB888 w wiadomości, do 1280 px, 60 kl./s, 8 Mb/s, koder programowy H.264. Dotyk przez kolejkę sesji i scrcpy. Dekoder FFmpeg zwraca RGB24 potokiem do tego samego programu Rust. Pominięto serwer HTTP, WebSocket i przeglądarkę T3. Koszt dekodera i potoku może odbiegać od kosztu w przeglądarce.
- [Pomiar](pnl-12a-android/src/main.rs) obejmuje 15 s po 3 s rozgrzewki. Liczy zmiany numeru klatki, oddzielnie powtórki. Czas od zlecenia dotyku do zmiany koloru środka w odebranej klatce, bez wyświetlenia. Przerwa co najmniej 750 ms, kolejny dotyk po reakcji na poprzedni. CPU to różnica czasu procesora procesów obecnych na obu końcach pomiaru, 100% oznacza jeden rdzeń. Osobno proces emulatora, osobno program i jego potomkowie do dwóch poziomów (Rust, Node, koder i dekoder). Bez GPU, usług systemowych i krótkich procesów pomocniczych. [Skrypt](pnl-12a-android/bench.py) zmienia kolejność co parę. Podaje mediany przebiegów, zakres oraz medianę i p95 wszystkich dotknięć.

## Warunkowa procedura porównania na Macu i PC

**Bez osobnej zgody na bezpośrednią obsługę emulatora nie wykonywać pomiaru z punktu 4.** Na Macu SDK i AVD są już gotowe. Przy obecnej decyzji właściciela wszelkie czynności na urządzeniu wymagają panelu T3.

1. Po przyjęciu warunków SDK przygotować [sdkmanager](https://developer.android.com/tools/sdkmanager), JDK 21, `platform-tools`, `emulator`, `platforms;android-35`, `build-tools;35.0.0` i jeden obraz AOSP `system-images;android-35;default;arm64-v8a` (PC x64 końcówka `x86_64`). Ustawić na czas sesji `ANDROID_HOME`, `JAVA_HOME` oraz `PATH` do JDK, `platform-tools`, Node, Pythona 3 i FFmpeg z libx264. Na PC sprawdzić wirtualizację oraz WHPX.
2. Utworzyć własny AVD `BC_PNL12A`, pionowo 720 × 1280, 320 dpi, 2 rdzenie i 2 GiB RAM. Nie nadpisywać istniejącego urządzenia. Otworzyć przez T3, sprawdzić nazwę, numer seryjny i PID. AVD wymaga aktywnego lokalnego gRPC. Nie wyłączać uwierzytelniania. Wskazać tylko właściwy plik `pid_N.ini` lub `pid_N_info.ini` z katalogu `avd/running` w katalogu tymczasowym (na Macu także `~/Library/Caches/TemporaryItems`). Nie wypisywać zawartości pliku. Pomiar steruje bezpośrednio, więc wymaga zgody właściciela.
3. W katalogu programu przygotować wydzielone katalogi danych i prywatną kopię Expo. Przykład na Macu dla świeżego katalogu roboczego z zainstalowaną paczką T3.

```sh
cd docs/testy/pnl-12a-android
export CARGO_BUILD_JOBS=3 CARGO_PROFILE_DEV_DEBUG=0
export BETTER_CODE_DATA_DIR="$(mktemp -d)" BETTER_CODE_AGENTS_DIR="$(mktemp -d)"
export HUB="$(mktemp -d)/expo"
python3 prepare-expo.py "$HOME/.t3/tools/expo-device-hub/0.26.1/node_modules/expo-device-hub"
cargo build --locked
python3 fixture.py
```

Na PC w PowerShell można użyć lokalnej kopii pakietu npm 0.26.1. Skrypt przygotowania kopiuje potrzebne pliki i pobiera [scrcpy-server 4.0](https://github.com/Genymobile/scrcpy/releases/tag/v4.0) do prywatnego katalogu. Ścieżka w `$ExpoSource` powinna wskazywać katalog zawierający `package.json` i `vendor`.

```powershell
Set-Location docs/testy/pnl-12a-android
$env:CARGO_BUILD_JOBS = '3'
$env:CARGO_PROFILE_DEV_DEBUG = '0'
$root = Join-Path $env:TEMP ([guid]::NewGuid().ToString())
$env:BETTER_CODE_DATA_DIR = Join-Path $root 'data'
$env:BETTER_CODE_AGENTS_DIR = Join-Path $root 'agents'
$env:HUB = Join-Path $root 'expo'
New-Item -ItemType Directory -Path $env:BETTER_CODE_DATA_DIR,$env:BETTER_CODE_AGENTS_DIR
python prepare-expo.py "$ExpoSource"
cargo build --locked
python fixture.py
```

4. Zainstalować `target/probe.apk` wyłącznie na wskazanym AVD, otworzyć `local.pnl12a.android` i potwierdzić na zrzucie paski oraz znacznik klatki. Zapewnić stałe warunki obciążenia i jednakowy stan panelu dla obu wariantów. Uruchomić poniższe polecenia z numerem seryjnym w `SERIAL` i ścieżką w `INI`. Na Windows użyć `python` i przekierowania do UTF-8, np. w PowerShell 7.4 lub nowszym.

```sh
python3 bench.py "$SERIAL" "$INI" 4 > results.jsonl
python3 bench.py results.jsonl
```

## Licencje

Warunki SDK dotyczą narzędzi Google i obrazu. Nie dołączamy ich do Better Code. Opis interfejsu w AOSP jest na Apache 2.0. Według plików licencji paczek [Expo Device Hub](https://github.com/expo/expo-device-hub) jest na MIT, `serve-emu` i [scrcpy](https://github.com/Genymobile/scrcpy) na Apache 2.0. [Licencja FFmpeg](https://ffmpeg.org/legal.html) zależy od konfiguracji. Lokalny `ffmpeg -L` wskazuje GPL 3 lub nowszą. Temurin zawiera GPL 2 z wyjątkiem Classpath. Zależności próby obejmują `tonic` i `sysinfo` na MIT oraz `prost` na Apache 2.0. W repozytorium pozostają źródła i plik blokady wersji. Przed dystrybucją osobno sprawdzić zależności wybranego modułu.
