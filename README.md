# OxiVR

OxiVR uruchamia gry z biblioteki Oculusa na PC na goglach innych firm. Podstawia grze własną bibliotekę LibOVR, która rozmawia z goglami przez OpenXR. Pełny opis jest w [docs/opis.md](docs/opis.md).

## Stan

Trwa etap 2 z 8. OxiVR obsługuje na razie tylko naszą grę testową: pozycję głowy i dłoni oraz pełny obraz w Direct3D 11, czyli wszystkie publiczne rodzaje warstw, głębię, podgląd na monitorze i siatkę pola widzenia. Nie ma jeszcze przycisków, wibracji, dźwięku ani instalatora, więc prawdziwe gry nie zadziałają.

Kod etapu 1 działa na Windowsie 11 z goglami Steam Frame i SteamVR 2.19.7: podmiana biblioteki, test główny, test widoczności i scena przeszły 27 grudnia 2026. W goglach sprawdzona była wersja zbudowana na Linuksie. Gogle były zdjęte tylko na około 3 sekundy, więc powrót obrazu po dłuższej przerwie nie jest jeszcze sprawdzony. Wersja zbudowana na Windowsie przechodzi w GitHub Actions testy reguł i podmiany biblioteki. Na XRMimic, czyli udawanych goglach, przechodzi 12 z 14 testów obrazu, ruchu i stanu sesji. Dwa pozostałe (brak gogli i różne pola widzenia oczu) czekają na funkcje, których XRMimic jeszcze nie ma: [ci/XRMIMIC.md](ci/XRMIMIC.md). Do tego czasu zadanie `windows` jest czerwone.

Obraz z etapu 2 nie był jeszcze sprawdzony na goglach. Etap skończy się, gdy na GitHub Actions przejdą testy `picture`, `picture_minor_24` i `room` oraz te same 12 testów co wcześniej, a człowiek obejrzy pokój testowy w goglach.

| Część | Zadanie |
|---|---|
| `crates/oxivr-core` | Typy i reguły LibOVR bez kodu Windows |
| `crates/oxivr` | `oxivr.dll`, czyli biblioteka podstawiana grze |
| `crates/oxivr-launch` | `oxivr-launch.exe`, który uruchamia grę z tą biblioteką |
| `crates/oxivr-testgame` | Gra testowa i testy całości |

## Budowanie

Wersję Rusta ustala `rust-toolchain.toml`. Zmienna `RUSTUP_TOOLCHAIN` jest ważniejsza niż ten plik, więc usuń ją, jeśli wskazuje inną wersję. Zmienna `RUSTFLAGS` wyłączyłaby ustawienia z `.cargo/config.toml`, więc też nie może być ustawiona.

Na Windowsie potrzebne są narzędzia C++ z Visual Studio 2022:

```powershell
cargo build --workspace
```

Obok `oxivr.dll` musi leżeć `openxr_loader.dll`. Pobiera go skrypt dla PowerShell 7, który z tym parametrem nie zmienia rejestru:

```powershell
./ci/setup-windows.ps1 -Target target/debug -DownloadOnly
```

Na Linuksie potrzebny jest mingw-w64. Taka wersja służy tylko do sprawdzenia, czy kod się buduje. Pliki dla graczy powstają na Windowsie.

```bash
rustup target add x86_64-pc-windows-gnu && cargo build --workspace --target x86_64-pc-windows-gnu
```

## Sprawdzanie

Na Linuksie i Windowsie, bez gogli i bez OpenXR:

```bash
cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
```

Na Windowsie to samo polecenie sprawdza też rysowanie warstw na programowej karcie graficznej (WARP). Na Linuksie ten kod tylko się kompiluje.

Kod dla Windowsa sprawdzany na Linuksie:

```bash
cargo clippy --workspace --all-targets --target x86_64-pc-windows-gnu -- -D warnings && cargo test --workspace --no-run --target x86_64-pc-windows-gnu
```

Czy biblioteka ma wszystkie 129 funkcji oryginału (po zbudowaniu na Linuksie):

```bash
bash ci/check-exports.sh target/x86_64-pc-windows-gnu/debug/oxivr.dll
```

Testy całości uruchamia zadanie `windows` w `.github/workflows/ci.yml`. Testy `swap::` sprawdzają podmianę biblioteki i nie potrzebują OpenXR. Testy `xr::` działają na XRMimic, czyli udawanych goglach. Pełny `ci/setup-windows.ps1` zmienia rejestr komputera, dlatego poza GitHub Actions odmawia pracy.

## Wersja XRMimic

`ci/xrmimic.json` to jedyne miejsce, które wskazuje wersję XRMimic. Dopóki pola są puste, zadanie `windows` celowo kończy się błędem przed testami `xr::`.

1. Znajdź wersję, która spełnia wymagania z [ci/XRMIMIC.md](ci/XRMIMIC.md). Brak wymagania psuje tylko testy wymienione w tamtej tabeli.
2. Wpisz w `repository` adres repozytorium, a w `commit` pełny, 40-znakowy skrót zapisany małymi literami.
3. Sprawdź, czy ta wersja się buduje:

```powershell
./ci/build-xrmimic.ps1 -Out xrmimic-dist
```

XRMimic służy tylko do testów i nie trafia do paczki dla graczy.

## Próba na goglach

Potrzebne są Windows 11, dowolne gogle i SteamVR ustawiony jako środowisko OpenXR.

1. Pobierz z GitHub Actions paczkę `oxivr`, rozpakuj ją i uruchom SteamVR. Polecenia wpisuj w PowerShellu w folderze paczki, bez uprawnień administratora.
2. Jeśli nie masz aplikacji Mety, ustaw w tym samym oknie zmienną poniżej i usuń z dalszych poleceń `--check-signature`. Podmiana nie potrzebuje pliku Mety.

```powershell
$env:LIBOVR_DLL_DIR = "$PWD"
```

3. Uruchom test główny:

```powershell
.\oxivr-launch.exe .\oxivr-testgame.exe --auto --suite core --minor 64 --check-signature --report core.json
```

4. Uruchom test gry, która czeka na widoczność. Kończy się sam po 10 sekundach, więc `"ended_by": "time_limit"` w raporcie jest tu poprawne.

```powershell
.\oxivr-launch.exe .\oxivr-testgame.exe --auto --suite visible-gated --minor 64 --check-signature --report visible.json
```

5. Uruchom scenę. Kończy ją Ctrl+C.

```powershell
.\oxivr-launch.exe .\oxivr-testgame.exe --scene
```

6. Połóż gogle nieruchomo i uruchom test obrazu:

```powershell
.\oxivr-launch.exe .\oxivr-testgame.exe --auto --suite picture --minor 64 --report picture.json
```

7. Uruchom pokój z warstwami. Program wypisuje, co powinno być widać. Po 300 klatkach zapisuje w bieżącym folderze plik `mirror.bmp`. Pokój kończy Ctrl+C.

```powershell
.\oxivr-launch.exe .\oxivr-testgame.exe --room
```

W scenie sprawdź, czy:

- podłoga stoi w miejscu, gdy ruszasz głową;
- kostki idą za dłońmi;
- każde oko widzi w rogu inny znak;
- obraz i dłonie wracają po otwarciu menu SteamVR i po zdjęciu gogli na minutę.

W pokoju sprawdź, czy:

- podłoga i filar stoją w miejscu i są tak ostre jak w scenie;
- filar zasłania część tablicy testowej;
- na tablicy da się odróżnić linie o grubości 2 pikseli, a jej półprzezroczysty brzeg nie ma ciemnej obwódki;
- walec w paski po prawej zakrzywia się wokół ciebie;
- kolory sześcianu są po tych stronach, które wypisał program;
- strzałka wskazuje w górę;
- mały panel zostaje w prawym dolnym rogu, gdy ruszasz głową;
- `mirror.bmp` pokazuje oba oczy, nieodwrócone i bez pasów po bokach.

Podczas pokoju zanotuj z wykresu klatek SteamVR czas pracy karty graficznej i liczbę zgubionych klatek przy zwykłym odświeżaniu.

W raportach żaden test nie może mieć wyniku `fail` ani `needs_human`. Porównaj też `refresh_rate` z raportu `core.json` z odświeżaniem w ustawieniach SteamVR.

Odeślij `core.json`, `visible.json`, `picture.json`, `mirror.bmp`, folder `%LOCALAPPDATA%\OxiVR\logs`, zanotowane liczby i opis tego, co było widać w scenie i w pokoju.

## Dokumenty

- [docs/opis.md](docs/opis.md): co program ma robić
- [docs/plan-etap-1.md](docs/plan-etap-1.md): etapy do wersji 1.0 i plan pierwszego (po angielsku)
- [docs/plan-etap-2.md](docs/plan-etap-2.md): plan etapu 2, czyli pełnego obrazu w Direct3D 11 (po angielsku)
- [docs/zachowanie-libovr.md](docs/zachowanie-libovr.md): jak działa biblioteka Mety (po angielsku)
- [docs/roznice-oxivr.md](docs/roznice-oxivr.md): czym OxiVR się od niej różni

## Licencja

[MIT](LICENSE)
