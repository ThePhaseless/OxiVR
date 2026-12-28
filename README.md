<img src="docs/oxivr.svg" width="96" alt="">

# OxiVR

OxiVR uruchamia gry z biblioteki Oculusa na PC na goglach innych firm. Podstawia grze własną bibliotekę LibOVR, która rozmawia z goglami przez OpenXR. Pełny opis jest w [docs/opis.md](docs/opis.md).

## Stan

Trwa etap 7 z 8. OxiVR przyjmuje obraz z gier w Direct3D 11, Direct3D 12, OpenGL i Vulkan. Obsługuje ruch głowy i dłoni, przyciski Touch i pada Xbox, wibracje, wybór głośników i mikrofonu, granice pokoju i centrowanie widoku. Ma też obsługę zdjętych i uśpionych gogli oraz utraty środowiska OpenXR. Okno `oxivr.exe` pokazuje gry z bibliotek Oculusa, uruchamia je na wybranym środowisku OpenXR i wpisuje do biblioteki SteamVR. To wystarcza do prób z pierwszymi 64-bitowymi grami, ale żadna prawdziwa gra nie była jeszcze sprawdzona. Gier 32-bitowych OxiVR nie obsługuje.

Kod etapu 1 działa na Windowsie 11 z goglami Steam Frame i SteamVR 2.19.7: podmiana biblioteki, test główny, test widoczności i scena przeszły 27 grudnia 2026. W goglach sprawdzona była wersja zbudowana na Linuksie. Gogle były zdjęte tylko na około 3 sekundy, więc powrót obrazu po dłuższej przerwie nie jest jeszcze sprawdzony. Wersja zbudowana na Windowsie przechodzi w GitHub Actions testy reguł i podmiany biblioteki. Na XRMimic, czyli udawanych goglach, przechodzą wszystkie testy obrazu, ruchu i stanu sesji. Wymagania wobec XRMimic opisuje [ci/XRMIMIC.md](ci/XRMIMIC.md).

Obraz z etapu 2 i sterowanie, dźwięk i pokój z etapu 3 nie były jeszcze sprawdzone na goglach. Etap 3 skończy się, gdy całe zadanie `windows` w GitHub Actions przejdzie, a człowiek wykona [próbę na goglach](#próba-na-goglach) i zagra 30 minut w Dance Central VR.

Direct3D 12, OpenGL i Vulkan z etapu 4 sprawdza zadanie `graphics` w GitHub Actions, ale tylko na programowych sterownikach. Na prawdziwej karcie nikt ich jeszcze nie widział. Programowy sterownik nie pokaże migotania, rozdartego obrazu ani kosztu kopiowania, dlatego potrzebna jest [próba na prawdziwej karcie](#próba-bibliotek-graficznych-na-prawdziwej-karcie).

Etap 5 dodał zdjęcie gogli, utratę gogli i środowiska OpenXR, zmianę ustawień gogli podczas gry, wszystkie granice wersji SDK i porównanie z biblioteką Mety. Jego testy przechodzą w GitHub Actions, a na goglach potrzebna jest [próba zmian stanu](#próba-zmian-stanu-na-goglach).

Etap 6 dodał listę gier, okno na pulpicie i wpisy w bibliotece SteamVR. Jego testy przechodzą w GitHub Actions na zmyślonych bibliotekach gier i ze zmyślonym SteamVR. Z prawdziwym SteamVR i prawdziwymi grami potrzebna jest [próba listy gier](#próba-listy-gier).

Do etapu 6 doszło nowe okno: półka z okładkami, kroki startu gry, wybór środowiska OpenXR, ikona gogli i start gier bez oprogramowania Mety. Testy okna przeszły na Windows Server 2025. Na Windows 11 okno było otwarte 28 grudnia 2026 bez gogli, a cała [próba okna](#próba-okna) jeszcze czeka.

Etap 7 dodał instalator, dezinstalator i przejście z Revive lub Revived. Testy na Windows Server 2025 instalują OxiVR, aktualizują go i usuwają, a potem porównują pliki i rejestr. Przejście sprawdzają na zmyślonym Revive. Na prawdziwym komputerze nikt jeszcze niczego z tego etapu nie sprawdził, dlatego potrzebna jest [próba instalatora](#próba-instalatora).

| Część | Zadanie |
|---|---|
| `crates/oxivr-core` | Typy i reguły LibOVR bez kodu Windows |
| `crates/oxivr` | `oxivr.dll`, czyli biblioteka podstawiana grze |
| `crates/oxivr-inject` | Wstawia `oxivr.dll` do uruchamianego programu; używają go `oxivr` i `oxivr-launch` |
| `crates/oxivr-launch` | `oxivr-launch.exe`, który uruchamia grę z tą biblioteką |
| `crates/oxivr-library` | Szuka gier, środowisk OpenXR i śladów Revive, pyta Windows i SteamVR o ich stan; używają go `oxivr-launch` i `oxivr-app` |
| `crates/oxivr-app` | Okno z półką gier i stroną przejścia z Revive, zbudowane na `windows-reactor`, czyli na kontrolkach WinUI 3. Po zbudowaniu nazywa się `oxivr-app.exe`, a po instalacji `oxivr.exe` |
| `crates/oxivr-testgame` | Gra testowa i testy całości |
| `crates/oxivr-testloader` | Zastępuje w testach `openxr_loader.dll` i psuje wywołania OpenXR. Nie trafia do instalatora |
| `crates/oxivr-testopenvr` | Zastępuje w testach `openvr_api.dll` ze SteamVR i zapisuje wywołania. Nie trafia do instalatora |

Skrypt instalatora i dezinstalatora leży w `installer/oxivr.iss`.

## Budowanie

Wersję Rusta ustala `rust-toolchain.toml`. Zmienna `RUSTUP_TOOLCHAIN` jest ważniejsza niż ten plik, więc usuń ją, jeśli wskazuje inną wersję. Zmienna `RUSTFLAGS` wyłączyłaby ustawienia z `.cargo/config.toml`, więc też nie może być ustawiona.

Na Windowsie potrzebne są narzędzia C++ z Visual Studio 2022:

```powershell
cargo build --workspace
```

Pierwsze budowanie na Windowsie pobiera 172 MB plików Windows App SDK i zostawia je w `%LOCALAPPDATA%\windows-reactor-setup`. Potem kopiuje obok programów około 207 plików. Okno potrzebuje z nich 34, wymienionych w `ci/windows-app-sdk/files.txt`. Skrypt dla PowerShell 7 sprawdza ich sumy i usuwa resztę:

```powershell
./ci/app-sdk.ps1 -Target target/debug
```

Bez tych plików `oxivr-app.exe` się nie otworzy. Nie są one na licencji MIT, a ich warunki opisuje [docs/licencje.md](docs/licencje.md).

Obok `oxivr.dll` musi leżeć `openxr_loader.dll`. Pobiera go skrypt dla PowerShell 7, który z tym parametrem nie zmienia rejestru:

```powershell
./ci/setup-windows.ps1 -Target target/debug -DownloadOnly
```

Na Linuksie potrzebny jest mingw-w64. Taka wersja służy tylko do sprawdzenia, czy kod się buduje. Pliki dla graczy powstają na Windowsie.

```bash
rustup target add x86_64-pc-windows-gnu && cargo build --workspace --target x86_64-pc-windows-gnu
```

### Instalator

Na Windowsie potrzebne są jeszcze [Inno Setup](https://jrsoftware.org/isinfo.php) 6.7 lub nowszy i PowerShell 7. Najpierw zbuduj programy w wersji dla graczy i pobierz `openxr_loader.dll`:

```powershell
cargo build --release -p oxivr -p oxivr-launch -p oxivr-app -p oxivr-testgame
```

```powershell
./ci/setup-windows.ps1 -Target target/release -DownloadOnly
```

Potem zbuduj instalator:

```powershell
./ci/installer.ps1 -Target target/release -Out target/setup
```

Gotowy plik to `target/setup/OxiVR-Setup.exe`. Obok, w `target/setup-package`, zostaje folder z plikami, które do niego weszły. Usuń go przed następnym budowaniem.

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

Testy całości uruchamiają zadania `windows` i `installer` w `.github/workflows/ci.yml`. Testy `swap::` sprawdzają podmianę biblioteki i nie potrzebują OpenXR. Testy `library::` sprawdzają listę gier, ich uruchamianie i wpisy w SteamVR. Testy `window::` klikają i piszą w prawdziwym oknie, tak jak gracz, a `takeover::` sprawdzają w nim przejście ze zmyślonego Revive. Testy `xr::` działają na XRMimic, czyli udawanych goglach, a testy `runtime::` uruchamiają na nim gry z okna. Część z nich bierze `oxivr_testloader.dll` zamiast prawdziwego `openxr_loader.dll`, żeby utracić sesję albo całe środowisko OpenXR.

Zadanie `installer` buduje programy w wersji dla graczy, a z nich instalator. Testy `install::` instalują nim OxiVR, także w wybranym folderze, aktualizują i usuwają, a potem porównują pliki i rejestr ze stanem sprzed instalacji. Na tych samych programach działają drugi raz testy `swap::` i `xr::`.

Testy `library::`, `window::`, `takeover::` i `runtime::` zmieniają rejestr, a testy okna także motyw i animacje Windows, więc działają tylko w GitHub Actions i w Piaskownicy Windows (Windows Sandbox). Testy `install::` działają tylko w GitHub Actions. Okno działa w nich z prawami zwykłego użytkownika i na dokładnie tych plikach Windows App SDK, które są w instalatorze. Zdjęcia okna w kolejnych stanach są potem w plikach zadania pod nazwą `window`, na przykład `shelf-light.png` i `start-dark.png`. Nazwy zdjęć przejścia z Revive zaczynają się od `move-`. Zdjęcia stron i komunikatów instalatora i dezinstalatora, w jasnym i ciemnym motywie, są pod nazwą `installer-pictures`.

Gra testowa ma dla tych testów osobne opcje. `--as-user <program>` uruchamia program z prawami zwykłego użytkownika. Przy `--plain`, czyli grze bez LibOVR, `--reach library`, `--reach session` albo `--reach picture` wykonuje kroki startu do podanego, `--hidden` ukrywa jej okno, a `--exit <kod>` kończy ją od razu z tym kodem.

Który test sprawdza które zachowanie, mówi [docs/lista-zachowan.md](docs/lista-zachowan.md). Zwykłe `cargo test` pilnuje, żeby testy z tej listy istniały.

Zadanie `graphics` bierze programy zbudowane w zadaniu `windows` i uruchamia na XRMimic testy `graphics::`, osobno dla Direct3D 12, OpenGL i Vulkan. OpenGL i Vulkan działają tam na programowych sterownikach Mesa. Mesa służy tylko do testów i nie trafia do instalatora. Test obrazu w Direct3D 12 działa drugi raz z warstwą debugowania Windows (`ci/check-d3d12.ps1`), która nie może zgłosić żadnego błędu.

Pełny `ci/setup-windows.ps1` zmienia rejestr komputera, dlatego działa tylko w GitHub Actions i w Piaskownicy Windows. `ci/sandbox.ps1` otwiera Piaskownicę, uruchamia w niej testy i zapisuje wyniki.

## Wersja XRMimic

`ci/xrmimic.json` to jedyne miejsce, które wskazuje wersję XRMimic. Dopóki pola są puste, zadanie `windows` celowo kończy się błędem przed testami `xr::`.

1. Znajdź wersję, która spełnia wymagania z [ci/XRMIMIC.md](ci/XRMIMIC.md). Brak wymagania psuje tylko testy wymienione w tamtej tabeli.
2. Wpisz w `repository` adres repozytorium, a w `commit` pełny, 40-znakowy skrót zapisany małymi literami.
3. Sprawdź, czy ta wersja się buduje:

```powershell
./ci/build-xrmimic.ps1 -Out xrmimic-dist
```

XRMimic służy tylko do testów i nie trafia do instalatora.

## Jak używać

Potrzebne są:

- 64-bitowy Windows 11;
- środowisko OpenXR dla twoich gogli, na przykład SteamVR, Virtual Desktop albo oprogramowanie Mety;
- gry. Te ze sklepu Mety instaluje jej aplikacja na PC, a inne wskazujesz sam.

1. Pobierz `OxiVR-Setup.exe` z GitHub Actions: otwórz najnowszy udany przebieg i znajdź plik na dole strony. Trzeba być zalogowanym w GitHubie.
2. Uruchom go zwykłym podwójnym kliknięciem, bez uprawnień administratora, i kliknij „Zainstaluj”. Jeśli wolisz inny folder, wybierz go wcześniej przyciskiem „Zmień…”. Po chwili otworzy się okno OxiVR. Później znajdziesz je w menu Start.
3. Sprawdź nazwę środowiska po prawej stronie paska tytułu. To na nim działają gry. Kliknij ją, żeby wybrać inne.
4. Kliknij okładkę gry.

Instalator nie jest podpisany certyfikatem, więc Windows może go zatrzymać:

- SmartScreen pokazuje niebieskie ostrzeżenie. Kliknij „Więcej informacji”, a potem „Uruchom mimo to”.
- Włączona Inteligentna kontrola aplikacji (Smart App Control) blokuje plik i nie daje żadnego sposobu, żeby go mimo to uruchomić.

### Aktualizacja i odinstalowanie

Żeby zaktualizować OxiVR, uruchom nowszy instalator i kliknij „Zaktualizuj”. Gdy działa okno OxiVR albo gra, instalator poprosi o ich zamknięcie. Folder się nie zmienia, a twoje dane zostają.

Odinstalujesz OxiVR w Ustawieniach Windows, w „Zainstalowanych aplikacjach”. Dezinstalator zapyta: „Zachować ustawienia OxiVR?”. Chodzi o dodane gry, ich nazwy i wybrane środowiska.

- „Zachowaj” zostawia je w `%LOCALAPPDATA%\OxiVR` dla następnej instalacji.
- „Usuń” kasuje je razem z programem.
- „Anuluj” przerywa odinstalowanie i niczego nie zmienia.

Jeśli OxiVR nie ma jeszcze takich danych, pytania nie będzie. Dzienniki znikają przy każdym odinstalowaniu.

Gdy SteamVR jest przy tym włączony, OxiVR od razu znika z jego biblioteki. Gdy jest wyłączony, na jego liście zostaje jedna ścieżka do pliku, którego już nie ma. SteamVR usunie ją przy następnym starcie.

Jeśli używasz OxiVR z rozpakowanego folderu, zainstaluj go, otwórz raz okno z menu Start i dopiero wtedy usuń stary folder. Wpisy w SteamVR będą już prowadzić do nowego miejsca.

### Przejście z Revive lub Revived

Gdy OxiVR znajdzie ślady Revive albo Revived, przy pierwszym otwarciu okna pokaże stronę „Przejdź z Revive” albo „Przejdź z Revived”. Wymienia ona gry do dodania oraz wpisy `hook.cmd` i pozycje w SteamVR do usunięcia. Do kliknięcia „Przenieś” nic się nie zmienia.

- Jeśli są wpisy `hook.cmd`, Windows zapyta o uprawnienia administratora. Odmowa zostawia wszystko bez zmian.
- Usuniętych wpisów OxiVR nie przywraca, także po odinstalowaniu.
- Dodane zostaną gry, które mają na pulpicie skrót do Revive. Gry z bibliotek Mety OxiVR znajduje sam. Resztę dodaj przez „Dodaj grę”.
- Na końcu możesz od razu odinstalować Revive albo Revived. Skrót do gry, który prowadził do niego, przestanie wtedy działać i można go usunąć.

Po „Nie teraz” strona czeka w liście na pasku tytułu, dopóki jest co przenosić.

### Start gry

Okładka wypełnia okno, a karta pokazuje cztery kroki: gra, OxiVR, środowisko OpenXR, gogle. Gdy wszystkie są gotowe, obraz jest w goglach. Esc albo strzałka na pasku tytułu wraca na półkę, a gra działa dalej.

- „Zabij” (czaszka) kończy grę. Gdy gra ma okno albo obraz w goglach, trzeba kliknąć drugi raz.
- „Pokaż” wyciąga okno gry na wierzch.
- Gdy start się nie uda, karta pokazuje nieudany krok, przyczynę, jeśli OxiVR ją zna, i koniec dziennika. Dziennik można skopiować albo otworzyć jego folder. „Ponów” próbuje jeszcze raz, a strzałka obok pozwala wybrać do tego inne środowisko.

Gra, która działa na monitorze i nie poprosiła o LibOVR, zatrzymuje się na pierwszym kroku. To nie jest błąd. Gry, które nie wpuszczają OxiVR, są na [liście nieobsługiwanych](docs/gry-nieobslugiwane.md).

### Środowisko OpenXR

- Lista na pasku tytułu ustawia środowisko wszystkich gier. Znak Windows oznacza domyślne w Windows.
- Menu gry (trzy kropki albo prawy przycisk myszy) ustawia środowisko tylko tej gry. Jego nazwa jest wtedy na okładce.
- Strzałka obok przycisku startu na okładce uruchamia grę na innym środowisku tylko raz.

Gra włączona z biblioteki SteamVR zawsze używa SteamVR. Gra z uprawnieniami administratora używa domyślnego środowiska Windows, bez względu na wybór w oknie.

Ikona gogli obok nazwy środowiska jest pełna, gdy gogle są podpięte, i przekreślona, gdy nie są. Blada znaczy, że nie wiadomo, na przykład dlatego, że program środowiska nie działa. OxiVR sprawdza gogle tylko wtedy, gdy jego okno jest na wierzchu i nie działa żadna gra z listy.

### Lista gier

- Ostatni kafelek, „Dodaj grę”, dodaje grę spoza biblioteki. Wskaż jej plik `.exe`.
- „Zmień nazwę” w menu gry albo klawisz F2 zmienia nazwę. Pusta przywraca poprzednią.
- „Usuń” w menu usuwa z listy grę, którą sam dodałeś. Jej pliki zostają na dysku.

### Biblioteka SteamVR

Uruchom SteamVR, gdy okno OxiVR jest otwarte. Gry trafią do jego biblioteki same, w zakładce „Non Steam”. Potem okno nie musi być otwarte: zmiany na liście pojawią się w SteamVR najpóźniej po jego następnym uruchomieniu.

Gdy gra włączona z tej biblioteki się nie uruchomi, OxiVR pokazuje na pulpicie komunikat z przyczyną. W goglach zobaczysz go w widoku pulpitu.

W Windows 11 starszym niż 24H2 przy uruchamianiu gry ze SteamVR pojawia się okno konsoli. Nie zamykaj go, dopóki gra działa.

### Gry bez oprogramowania Mety

OxiVR uruchamia gry także bez oprogramowania Mety, ale części z nich to nie wystarczy:

- W sprawdzonych wersjach SDK od 1.3 do 1.55 gra sama sprawdza podpis pliku Mety, więc potrzebuje zainstalowanej aplikacji Mety. W SDK 1.64 już tego nie robi. Wersji pomiędzy nimi nie sprawdzaliśmy.
- Gra, która pyta usługę Mety o zakup, potrzebuje działającej usługi.

OxiVR nie omija żadnego z tych sprawdzeń. Czy oprogramowanie Mety działa, mówi wiersz pod listą środowisk na pasku tytułu.

### Dzienniki

Folder `%LOCALAPPDATA%\OxiVR\logs` otworzysz przyciskiem „Dziennik” pod listą środowisk. Każdy uruchomiony program ma w nim własny plik. OxiVR zostawia 50 najnowszych takich plików, a starsze usuwa przy otwarciu okna i przy odświeżaniu biblioteki SteamVR. Usuwa je też odinstalowanie OxiVR. Jeśli chcesz zachować dziennik, skopiuj go gdzie indziej. `oxivr-sync.log` i `oxivr-headset.log` są zawsze po jednym i mówią o ostatnim wpisie do SteamVR i ostatnim pytaniu o gogle.

## Uruchamianie gry z wiersza poleceń

Potrzebne są Windows 11, środowisko OpenXR ustawione w Windows jako domyślne i 64-bitowa gra. Otwórz PowerShell i przejdź do folderu OxiVR. Domyślnie jest tutaj, a jeśli przy instalacji wybrałeś inny, wpisz jego ścieżkę:

```powershell
cd "$env:LOCALAPPDATA\Programs\OxiVR"
```

Potem uruchom grę, podając jej ścieżkę:

```powershell
.\oxivr-launch.exe "D:\Gry\Moja gra\Gra.exe"
```

Jeśli gra potrzebuje argumentów, dopisz je na końcu. Taki start nie korzysta ze środowiska wybranego w oknie. Inne środowisko wskazuje zmienna `XR_RUNTIME_JSON` ze ścieżką do jego pliku `.json`.

Wiele gier zaczyna od małego programu, który dopiero uruchamia właściwą grę. OxiVR wchodzi do każdego 64-bitowego programu, który gra uruchomi funkcją `CreateProcess`, a `oxivr-launch.exe` kończy się dopiero po ostatnim programie z folderu gry. Jeśli gra już działa, drugie uruchomienie tylko pokazuje jej okno. Zostaje też kilka przypadków szczególnych:

- Na program z innego folderu, na przykład przeglądarkę albo SteamVR, `oxivr-launch.exe` nie czeka. Taki program nie przeszkadza też w ponownym uruchomieniu gry.
- Za folder gry `oxivr-launch.exe` uważa folder wskazanego pliku `.exe`. Tak samo jest z grą dodaną w oknie. Jeśli gra ma kilka programów w różnych podfolderach, wskaż ten, który leży najwyżej.
- Gra uruchomiona inaczej, na przykład przez usługę Windows albo z konta innego użytkownika, działa bez OxiVR.
- Program, który gra celowo odłączyła od siebie (`CREATE_BREAKAWAY_FROM_JOB`), dostaje OxiVR, ale `oxivr-launch.exe` na niego nie czeka.
- Programy 32-bitowe działają bez OxiVR.

Każdy uruchomiony przez grę program ma w [dziennikach](#dzienniki) wiersz z nazwą i informacją, czy OxiVR do niego wszedł.

## Próba instalatora

Ta próba sprawdza etap 7 i zajmuje około 15 minut. Najlepiej zrobić ją na komputerze z Revive albo Revived. Przed każdym odinstalowaniem skopiuj folder `%LOCALAPPDATA%\OxiVR\logs`, bo dezinstalator go usuwa.

1. Pobierz `OxiVR-Setup.exe` i zainstaluj OxiVR. Jeśli masz drugi dysk, wybierz na nim folder przyciskiem „Zmień…”. Zapisz dokładnie, co pokazał SmartScreen.
2. Jeśli masz Revive albo Revived, kliknij „Przenieś”. Zanotuj, o jaki program pyta Windows. Sprawdź listę gier, a potem kliknij „Odinstaluj”.
3. Uruchom SteamVR i jedną grę w goglach.
4. Gdy gra działa, uruchom instalator jeszcze raz. Ma poprosić o zamknięcie OxiVR i gier. Zamknij je i kliknij „Spróbuj ponownie”: instalacja ma dojść do końca.
5. Odinstaluj OxiVR przy włączonym SteamVR. Zamknij SteamVR i uruchom go ponownie. W jego bibliotece nie może być pozycji OxiVR. Poszukaj też plików `oxivr.*` w folderze `config\vrappconfig` SteamVR, zwykle `C:\Program Files (x86)\Steam\config\vrappconfig`, i zanotuj, czy jakieś wróciły.
6. Zainstaluj OxiVR jeszcze raz, uruchom SteamVR, poczekaj na gry w jego bibliotece i zamknij go. Odinstaluj OxiVR przy wyłączonym SteamVR, a potem powtórz sprawdzenie z punktu 5.

Odeślij notatki i skopiowane dzienniki.

## Próba listy gier

Ta próba sprawdza etap 6 z prawdziwym SteamVR i prawdziwymi grami. Zajmuje około 20 minut. Potrzebne są aplikacja Mety i co najmniej jedna gra z jej biblioteki.

1. Przy wyłączonym SteamVR zainstaluj OxiVR i zostaw otwarte jego okno. Potem uruchom SteamVR. Gry mają się pojawić w jego bibliotece bez żadnego kliknięcia. Zanotuj, które mają złą nazwę i czy widać okładki.
2. Uruchom jedną grę z biblioteki SteamVR, a drugą z okna. W pliku `logs\vrserver.txt` w folderze Steam obie mają mieć klucz zaczynający się od `oxivr.game.`
3. Kliknij grę w oknie dwa razy szybko po sobie, a potem uruchom ją jeszcze raz z biblioteki SteamVR. Ma działać jedna kopia.
4. Uruchom grę, która nie używa LibOVR, jeśli taką masz.
5. Zmień nazwę pliku `.exe` gry i uruchom ją z biblioteki SteamVR. Na pulpicie ma być komunikat. Uruchom ją też z okna: karta ma podać przyczynę, bez osobnego komunikatu. Przywróć nazwę i uruchom grę ponownie. SteamVR nie może twierdzić, że gra już działa.
6. Wyjdź z gry przez menu SteamVR i zanotuj, czy SteamVR też się zamknął.
7. Otwórz listę środowisk na pasku tytułu i zatrzymaj usługę Mety (`OVRService`). Wiersz o Mecie ma się zmienić. Potem włącz usługę z powrotem.
8. Zamknij okno, zainstaluj lub usuń grę w aplikacji Mety i uruchom SteamVR od nowa. Lista w jego bibliotece ma być aktualna.

Odeślij folder `%LOCALAPPDATA%\OxiVR\logs`, notatki i opis tego, co było inaczej.

## Próba okna

Ta próba sprawdza to, czego nie widać w GitHub Actions. Zajmuje około 30 minut. Potrzebne są Windows 11, gogle i co najmniej dwa środowiska OpenXR, najlepiej SteamVR, Virtual Desktop i oprogramowanie Mety.

1. Zainstaluj OxiVR i otwórz okno na jasnym i na ciemnym motywie Windows. Przez tło okna ma prześwitywać tapeta. Przełącz też Windows na wysoki kontrast.
2. Kliknij okładkę i wróć na półkę. Okładka ma płynnie urosnąć z kafelka i do niego wrócić.
3. Dodaj grę. Po pustym kafelku ma przebiec pas światła. Kliknij „Zabij” w działającej grze: czaszka ma bić, a gra działać do drugiego kliknięcia.
4. Przejdź okno samą klawiaturą i z Narratorem. Narrator ma czytać nazwy gier, przyciski i kolejne kroki startu.
5. Uruchom tę samą grę na każdym środowisku. Zanotuj, na którym kroku się zatrzymuje, jeśli nie dojdzie do końca.
6. Przy oknie na wierzchu odłącz i podłącz gogle. Ikona ma się zmienić w ciągu kilkunastu sekund. Zamknij program środowiska: ikona ma zblednąć, a OxiVR nie może go sam uruchomić.
7. Włącz grę VR ze Steama, której nie ma na liście OxiVR. Graj kilka minut z oknem OxiVR w tle, a potem kilka minut z tym oknem na wierzchu. Nic nie może jej przerwać.
8. Uruchom grę, w której VR jest dodatkiem, przy odłączonych goglach. Zagraj na monitorze i zamknij ją. Karta nie może pokazać błędu.
9. Jeśli masz grę na SDK 1.64, uruchom ją na komputerze bez oprogramowania Mety.

Odeślij folder `%LOCALAPPDATA%\OxiVR\logs`, notatki i zdjęcia tego, co wygląda źle.

## Próba na goglach

Potrzebne są Windows 11, dowolne gogle i SteamVR ustawiony jako środowisko OpenXR. Część z etapu 3, czyli punkty 3 i 8–10, zajmuje około 45 minut.

1. [Zainstaluj OxiVR](#jak-używać) i uruchom SteamVR. Polecenia wpisuj w PowerShellu bez uprawnień administratora, w folderze programu. Domyślnie jest tutaj, a jeśli przy instalacji wybrałeś inny, wpisz jego ścieżkę:

```powershell
cd "$env:LOCALAPPDATA\Programs\OxiVR"
```

Raporty i `mirror.bmp` zapisują się w tym folderze. Po odesłaniu usuń je sam, bo odinstalowanie kasuje tylko pliki, które zainstalowało.

2. Jeśli nie masz aplikacji Mety, usuń z dalszych poleceń `--check-signature`. Podmiana nie potrzebuje pliku Mety.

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

1. Zmierz bibliotekę Mety. Bez `oxivr-launch.exe` gra testowa znajduje ją sama.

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
- [docs/plan-etap-6.md](docs/plan-etap-6.md): plan etapu 6, czyli listy gier, okna i biblioteki SteamVR (po angielsku)
- [docs/plan-etap-7.md](docs/plan-etap-7.md): plan etapu 7, czyli instalatora i przejścia z Revive (po angielsku)
- [docs/plan-okno.md](docs/plan-okno.md): plan nowego okna, z wymiarami i odstępstwami od wzoru (po angielsku)
- [docs/zachowanie-libovr.md](docs/zachowanie-libovr.md): jak działa biblioteka Mety (po angielsku)
- [docs/biblioteki-gier.md](docs/biblioteki-gier.md): jak Meta i SteamVR zapisują listy gier, skąd wiadomo, jakie są środowiska OpenXR, i co zostawia Revive (po angielsku)
- [docs/gry-nieobslugiwane.md](docs/gry-nieobslugiwane.md): gry, które nie wpuszczają OxiVR
- [docs/roznice-oxivr.md](docs/roznice-oxivr.md): czym OxiVR różni się od biblioteki Mety
- [docs/lista-zachowan.md](docs/lista-zachowan.md): które testy sprawdzają które zachowanie
- [docs/licencje.md](docs/licencje.md): co w instalatorze nie jest nasze i na jakich warunkach

## Licencja

[MIT](LICENSE). Pliki Windows App SDK w instalatorze i ich teksty w `ci/windows-app-sdk` mają warunki Microsoftu, a inne wbudowane biblioteki własne licencje. Opisuje je [docs/licencje.md](docs/licencje.md).
