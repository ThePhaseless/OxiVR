# OxiVR

OxiVR uruchamia gry z biblioteki Oculusa na PC na goglach innych firm. Podstawia grze własną bibliotekę LibOVR, która rozmawia z goglami przez OpenXR. Pełny opis jest w [docs/opis.md](docs/opis.md).

## Stan

Trwa etap 5 z 8. OxiVR przyjmuje obraz z gier w Direct3D 11, Direct3D 12, OpenGL i Vulkan. Obsługuje ruch głowy i dłoni, przyciski Touch i pada Xbox, wibracje, wybór głośników i mikrofonu, granice pokoju i centrowanie widoku. Ma też obsługę zdjętych i uśpionych gogli oraz utraty środowiska OpenXR. To wystarcza do prób z pierwszymi 64-bitowymi grami, ale żadna prawdziwa gra nie była jeszcze sprawdzona. Nie ma jeszcze instalatora ani obsługi gier 32-bitowych.

Kod etapu 1 działa na Windowsie 11 z goglami Steam Frame i SteamVR 2.19.7: podmiana biblioteki, test główny, test widoczności i scena przeszły 27 grudnia 2026. W goglach sprawdzona była wersja zbudowana na Linuksie. Gogle były zdjęte tylko na około 3 sekundy, więc powrót obrazu po dłuższej przerwie nie jest jeszcze sprawdzony. Wersja zbudowana na Windowsie przechodzi w GitHub Actions testy reguł i podmiany biblioteki. Na XRMimic, czyli udawanych goglach, przechodzą wszystkie testy obrazu, ruchu i stanu sesji. Wymagania wobec XRMimic opisuje [ci/XRMIMIC.md](ci/XRMIMIC.md).

Obraz z etapu 2 i sterowanie, dźwięk i pokój z etapu 3 nie były jeszcze sprawdzone na goglach. Etap 3 skończy się, gdy całe zadanie `windows` w GitHub Actions przejdzie, a człowiek wykona [próbę na goglach](#próba-na-goglach) i zagra 30 minut w Dance Central VR.

Direct3D 12, OpenGL i Vulkan z etapu 4 sprawdza zadanie `graphics` w GitHub Actions, ale tylko na programowych sterownikach. Na prawdziwej karcie nikt ich jeszcze nie widział. Programowy sterownik nie pokaże migotania, rozdartego obrazu ani kosztu kopiowania, dlatego potrzebna jest [próba na prawdziwej karcie](#próba-bibliotek-graficznych-na-prawdziwej-karcie).

Etap 5 dodał zdjęcie gogli, utratę gogli i środowiska OpenXR, zmianę ustawień gogli podczas gry, wszystkie granice wersji SDK i porównanie z biblioteką Mety. Kod Windows z tego etapu był na razie tylko zbudowany na Linuksie. Jego testy uruchomi dopiero GitHub Actions, a na goglach potrzebna jest [próba zmian stanu](#próba-zmian-stanu-na-goglach).

| Część | Zadanie |
|---|---|
| `crates/oxivr-core` | Typy i reguły LibOVR bez kodu Windows |
| `crates/oxivr` | `oxivr.dll`, czyli biblioteka podstawiana grze |
| `crates/oxivr-inject` | Wstawia `oxivr.dll` do uruchamianego programu; używają go `oxivr` i `oxivr-launch` |
| `crates/oxivr-launch` | `oxivr-launch.exe`, który uruchamia grę z tą biblioteką |
| `crates/oxivr-testgame` | Gra testowa i testy całości |
| `crates/oxivr-testloader` | Zastępuje w testach `openxr_loader.dll` i psuje wywołania OpenXR. Nie trafia do paczki dla graczy |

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

Testy całości uruchamia zadanie `windows` w `.github/workflows/ci.yml`. Testy `swap::` sprawdzają podmianę biblioteki i nie potrzebują OpenXR. Testy `xr::` działają na XRMimic, czyli udawanych goglach. Część z nich bierze `oxivr_testloader.dll` zamiast prawdziwego `openxr_loader.dll`, żeby utracić sesję albo całe środowisko OpenXR.

Który test sprawdza które zachowanie, mówi [docs/lista-zachowan.md](docs/lista-zachowan.md). Zwykłe `cargo test` pilnuje, żeby testy z tej listy istniały.

Zadanie `graphics` bierze programy zbudowane w zadaniu `windows` i uruchamia na XRMimic testy `graphics::`, osobno dla Direct3D 12, OpenGL i Vulkan. OpenGL i Vulkan działają tam na programowych sterownikach Mesa. Mesa służy tylko do testów i nie trafia do paczki dla graczy. Test obrazu w Direct3D 12 działa drugi raz z warstwą debugowania Windows (`ci/check-d3d12.ps1`), która nie może zgłosić żadnego błędu.

Pełny `ci/setup-windows.ps1` zmienia rejestr komputera, dlatego poza GitHub Actions odmawia pracy.

## Wersja XRMimic

`ci/xrmimic.json` to jedyne miejsce, które wskazuje wersję XRMimic. Dopóki pola są puste, zadanie `windows` celowo kończy się błędem przed testami `xr::`.

1. Znajdź wersję, która spełnia wymagania z [ci/XRMIMIC.md](ci/XRMIMIC.md). Brak wymagania psuje tylko testy wymienione w tamtej tabeli.
2. Wpisz w `repository` adres repozytorium, a w `commit` pełny, 40-znakowy skrót zapisany małymi literami.
3. Sprawdź, czy ta wersja się buduje:

```powershell
./ci/build-xrmimic.ps1 -Out xrmimic-dist
```

XRMimic służy tylko do testów i nie trafia do paczki dla graczy.

## Uruchamianie gry

Potrzebne są Windows 11, SteamVR ustawiony jako środowisko OpenXR i 64-bitowa gra, która używa LibOVR. Paczka `oxivr` z GitHub Actions zawiera wszystkie pliki. W jej folderze wpisz w PowerShellu, ze ścieżką do swojej gry:

```powershell
.\oxivr-launch.exe "D:\Gry\Moja gra\Gra.exe"
```

Jeśli gra potrzebuje argumentów, dopisz je na końcu. Bez zainstalowanej aplikacji Mety ustaw najpierw w tym samym oknie zmienną `LIBOVR_DLL_DIR`, tak jak w punkcie 2 próby na goglach.

Wiele gier zaczyna od małego programu, który dopiero uruchamia właściwą grę. OxiVR wchodzi do każdego 64-bitowego programu, który gra uruchomi funkcją `CreateProcess`, a `oxivr-launch.exe` kończy się dopiero po ostatnim z nich. Na SteamVR nie czeka, nawet gdy uruchomiła go gra. Zostaje też kilka przypadków szczególnych:

- Jeśli gra otworzy przeglądarkę, `oxivr-launch.exe` może czekać na jej zamknięcie. Grze to nie przeszkadza.
- Gra uruchomiona inaczej, na przykład przez usługę Windows albo z konta innego użytkownika, działa bez OxiVR.
- Program, który gra celowo odłączyła od siebie (`CREATE_BREAKAWAY_FROM_JOB`), dostaje OxiVR, ale `oxivr-launch.exe` na niego nie czeka.
- Programy 32-bitowe działają bez OxiVR.

Dzienniki są w folderze `%LOCALAPPDATA%\OxiVR\logs`. Każdy uruchomiony przez grę program ma w nich wiersz z nazwą i informacją, czy OxiVR do niego wszedł.

## Próba na goglach

Potrzebne są Windows 11, dowolne gogle i SteamVR ustawiony jako środowisko OpenXR. Część z etapu 3, czyli punkty 3 i 8–10, zajmuje około 45 minut.

1. Pobierz z GitHub Actions paczkę `oxivr`, rozpakuj ją i uruchom SteamVR. Polecenia wpisuj w PowerShellu w folderze paczki, bez uprawnień administratora.
2. Jeśli nie masz aplikacji Mety, ustaw w tym samym oknie zmienną poniżej i usuń z dalszych poleceń `--check-signature`. Podmiana nie potrzebuje pliku Mety.

```powershell
$env:LIBOVR_DLL_DIR = "$PWD"
```

3. Załóż gogle i uruchom test główny. Nie zdejmuj ich do końca testu, bo część sprawdzeń czeka na dane kontrolerów, a zdjęte gogle ich nie dają.

```powershell
.\oxivr-launch.exe .\oxivr-testgame.exe --auto --suite core --minor 64 --check-signature --report core.json
```

4. Nie zdejmując gogli, uruchom test gry, która wysyła klatki tylko wtedy, gdy ją widać i gdy gogle są na głowie. Kończy się sam po 10 sekundach, więc `"ended_by": "time_limit"` w raporcie jest tu poprawne.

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

8. Uruchom pokój ze sterowaniem i sprawdź go według listy niżej. Raport wypisuje nazwy głośników i mikrofonu.

```powershell
.\oxivr-launch.exe .\oxivr-testgame.exe --play
```

9. Zagraj 30 minut w Dance Central VR, uruchomione przez `oxivr-launch.exe`. Gra ma się włączyć i działać bez awarii, z dźwiękiem, dłońmi, menu i wibracjami.

10. Zamknij całkiem SteamVR i powtórz polecenie z punktu 8, żeby SteamVR uruchomiła sama gra. Potem zamknij okno gry. `oxivr-launch.exe` ma się od razu zakończyć, a SteamVR ma działać dalej. W dzienniku gry testowej programy środowiska OpenXR mają dopisek, że OxiVR je pominął („left alone”). Żaden dziennik nie może mieć nazwy programu SteamVR.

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

W pokoju ze sterowaniem sprawdź, czy:

- promienie wskazują tam, gdzie dłonie, a kostki leżą w dłoniach;
- każdy przycisk, dotyk, spust i gałka zapala swoje pole;
- spust pod palcem wskazującym włącza wibracje, a puszczenie go je kończy;
- boczny przycisk daje trzy osobne krótkie impulsy;
- A lub X włącza dźwięk w goglach;
- B lub Y ustawia cię na środku, twarzą do przodu, a centrowanie widoku w SteamVR robi to samo;
- słupki stoją na krawędzi obszaru gry;
- pokój radzi sobie z wyłączeniem i ponownym włączeniem jednego kontrolera;
- pola pada Xbox zapalają się, gdy z niego korzystasz, a jedno naciśnięcie A na padzie włącza wibracje na około 2,5 s.

Podczas pokoju z warstwami zanotuj z wykresu klatek SteamVR czas pracy karty graficznej i liczbę zgubionych klatek przy zwykłym odświeżaniu.

W raportach z punktów 3, 4 i 6 żaden test nie może mieć wyniku `fail` ani `needs_human`. Próbka `audio` w `core.json` powinna podawać gogle albo domyślne urządzenia dźwiękowe Windows. Porównaj też `refresh_rate` z raportu `core.json` z odświeżaniem w ustawieniach SteamVR.

Odeślij `core.json`, `visible.json`, `picture.json`, `mirror.bmp`, folder `%LOCALAPPDATA%\OxiVR\logs`, zanotowane liczby i opis tego, co było widać w scenie i w obu pokojach. W dzienniku ważne są wiersze o podłączonych kontrolerach, urządzeniach dźwiękowych i uruchomionych programach.

## Próba bibliotek graficznych na prawdziwej karcie

Ta próba sprawdza grę testową w Direct3D 12, OpenGL i Vulkan. Zajmuje około 15 minut. Przygotowanie jest takie jak w punktach 1 i 2 [próby na goglach](#próba-na-goglach).

1. Uruchom pokój w Direct3D 11, żeby mieć obraz do porównania. Zanotuj z wykresu klatek SteamVR czas pracy karty graficznej. Każdy pokój kończy Ctrl+C.

```powershell
.\oxivr-launch.exe .\oxivr-testgame.exe --room --graphics d3d11
```

2. Direct3D 12: połóż gogle nieruchomo i uruchom test obrazu, a po nim pokój.

```powershell
.\oxivr-launch.exe .\oxivr-testgame.exe --auto --suite picture --graphics d3d12 --report d3d12.json
```

```powershell
.\oxivr-launch.exe .\oxivr-testgame.exe --room --graphics d3d12
```

3. OpenGL, tak samo:

```powershell
.\oxivr-launch.exe .\oxivr-testgame.exe --auto --suite picture --graphics opengl --report opengl.json
```

```powershell
.\oxivr-launch.exe .\oxivr-testgame.exe --room --graphics opengl
```

4. Vulkan, tak samo:

```powershell
.\oxivr-launch.exe .\oxivr-testgame.exe --auto --suite picture --graphics vulkan --report vulkan.json
```

```powershell
.\oxivr-launch.exe .\oxivr-testgame.exe --room --graphics vulkan
```

W każdym pokoju z punktów 2–4 sprawdź, czy:

- wygląda tak samo jak w Direct3D 11;
- nic nie migocze, nie rwie się i nie spóźnia;
- nigdzie nie ma kolorowych kwadratów;
- `mirror.bmp` nie jest odwrócony. Każdy pokój zapisuje ten plik od nowa, więc obejrzyj go przed uruchomieniem następnego.

Przy każdym pokoju zanotuj czas pracy karty graficznej, tak jak w punkcie 1.

Po próbie OpenGL i po próbie Vulkan otwórz najnowszy dziennik gry testowej w folderze `%LOCALAPPDATA%\OxiVR\logs` i znajdź wiersz o udostępnianiu tekstur. W Vulkanie zaczyna się od `Vulkan` zamiast `OpenGL`:

| Wiersz w dzienniku | Co znaczy |
|---|---|
| `OpenGL shares textures with Direct3D 11` i żadnego wiersza z `goes through memory` | Dobrze: obraz zostaje na karcie. |
| `OpenGL cannot share a texture (...), so its picture goes through memory` | Jeden rodzaj tekstury idzie wolniejszą drogą, przez pamięć komputera. Warto to zgłosić. |
| `OpenGL cannot share textures (...), so every picture goes through memory` | Wszystkie tekstury idą wolniejszą drogą. Warto to zgłosić. |

Tekst w nawiasie podaje powód. Direct3D 12 zawsze udostępnia tekstury, więc nie ma takiego wiersza.

W raportach żaden test nie może mieć wyniku `fail`. Nazwy testów zakończone na `is refused` są w porządku: wymieniają formaty, których karta nie ma w danej bibliotece, na przykład D24S8 w Vulkanie na kartach AMD.

Odeślij `d3d12.json`, `opengl.json`, `vulkan.json`, zanotowane czasy, folder `%LOCALAPPDATA%\OxiVR\logs` i opis tego, co było widać.

## Próba zmian stanu na goglach

Ta próba sprawdza etap 5. Punkty 1–6 zajmują około 15 minut. Przygotowanie jest takie jak w punktach 1 i 2 [próby na goglach](#próba-na-goglach).

1. Uruchom pokój ze sterowaniem. Zdejmij gogle na minutę i załóż je z powrotem. Obraz, dłonie i miejsce w pokoju mają być takie jak przedtem.

```powershell
.\oxivr-launch.exe .\oxivr-testgame.exe --play
```

2. Otwórz i zamknij menu SteamVR. Dłonie mają zniknąć i wrócić.
3. Jeśli gogle na to pozwalają, zmień rozstaw oczu i odświeżanie. Obraz ma nadal wyglądać dobrze.
4. Zamknij SteamVR, gdy pokój działa. Program ma się sam zakończyć albo napisać, co stracił. Nie może się zawiesić. Potem uruchom SteamVR i pokój jeszcze raz.
5. Powtórz punkt 4 w prawdziwej grze.
6. Odeślij folder `%LOCALAPPDATA%\OxiVR\logs` i opis tego, co było widać.

## Porównanie z biblioteką Mety

Gra testowa potrafi zapisać, jak dana biblioteka odpowiada na wszystkie pytania z zestawu `core`. Potrzebne są gogle Mety z ich oprogramowaniem i zgoda na nieznane źródła w aplikacji Mety. Żaden inny program VR nie może wtedy działać. Pomiar pomija to, co zmieniłoby twoje ustawienia albo zamknęło bibliotekę Mety.

1. Zmierz bibliotekę Mety. Bez `oxivr-launch.exe` gra testowa znajduje ją sama. W oknie, w którym ustawiono `LIBOVR_DLL_DIR`, najpierw usuń tę zmienną.

```powershell
foreach ($minor in 3,16,24,37,64) { .\oxivr-testgame.exe --measure "meta-$minor.txt" --minor $minor }
```

2. Zmierz tak samo OxiVR:

```powershell
foreach ($minor in 3,16,24,37,64) { .\oxivr-launch.exe .\oxivr-testgame.exe --measure "oxivr-$minor.txt" --minor $minor }
```

3. Porównaj pliki tej samej wersji:

```powershell
Compare-Object (Get-Content oxivr-64.txt) (Get-Content meta-64.txt)
```

Pierwszy wiersz pliku podaje wersję biblioteki. Błędem mogą być tylko różnice powyżej nagłówka `# values`. Część z nich jest celowa i opisana w [docs/roznice-oxivr.md](docs/roznice-oxivr.md). Poniżej są wartości, na przykład pozycje i czasy, które porównuje się na oko. Pliki zawierają tylko odpowiedzi biblioteki, bez ścieżek i nazw urządzeń dźwiękowych.

Inny plik biblioteki wskazuje opcja `--library`, a inną bibliotekę graficzną opcja `--graphics`.

## Dokumenty

- [docs/opis.md](docs/opis.md): co program ma robić
- [docs/plan-etap-1.md](docs/plan-etap-1.md): etapy do wersji 1.0 i plan pierwszego (po angielsku)
- [docs/plan-etap-2.md](docs/plan-etap-2.md): plan etapu 2, czyli pełnego obrazu w Direct3D 11 (po angielsku)
- [docs/plan-etap-3.md](docs/plan-etap-3.md): plan etapu 3, czyli sterowania, dźwięku i pokoju (po angielsku)
- [docs/plan-etap-4.md](docs/plan-etap-4.md): plan etapu 4, czyli gier w Direct3D 12, OpenGL i Vulkan (po angielsku)
- [docs/plan-etap-5.md](docs/plan-etap-5.md): plan etapu 5, czyli zdjętych i utraconych gogli, starych SDK i pełnych testów (po angielsku)
- [docs/zachowanie-libovr.md](docs/zachowanie-libovr.md): jak działa biblioteka Mety (po angielsku)
- [docs/roznice-oxivr.md](docs/roznice-oxivr.md): czym OxiVR się od niej różni
- [docs/lista-zachowan.md](docs/lista-zachowan.md): które testy sprawdzają które zachowanie

## Licencja

[MIT](LICENSE)
