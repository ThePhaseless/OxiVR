# OxiVR: opis projektu

Stan: zatwierdzony 26 grudnia 2026, poprawiony 27 grudnia 2026 po zbadaniu bibliotek gier i SteamVR, a potem po zatwierdzeniu nowego okna i przy pracach nad instalatorem. To opis tego, co program ma robić. Plan prac powstanie osobno.

## Cel

OxiVR uruchamia gry z biblioteki Oculusa na PC na goglach innych firm. Gracz instaluje program, widzi swoje gry w bibliotece SteamVR i je włącza.

Powstaje od zera, bo przegląd kodu Revived znalazł 178 błędów, z czego większość to zła logika i niezgodność z oryginalnym oprogramowaniem Mety. Nie ma tam testów, które by je wyłapały.

## Zasady

1. **Jedno zachowanie dla wszystkich gier.** Program nie sprawdza nazwy gry ani pliku. Dzięki temu poprawka dla jednej gry pomaga też tym, których problemów nie znamy.
2. **Wzorcem jest oprogramowanie Mety.** Gdy gra się psuje, szukamy różnicy między OxiVR a oryginałem i usuwamy ją dla wszystkich. Zachowanie oryginału ustalamy z publicznej dokumentacji i z analizy jego biblioteki, a pomiar na goglach Mety jest dodatkowym potwierdzeniem. Brak pomiaru nie wstrzymuje prac. Punktem odniesienia jest biblioteka Mety w wersji 210; ustalone reguły są w [zachowanie-libovr.md](zachowanie-libovr.md).
3. **Usuwamy przyczyny.** Sztuczne przerwy, zgadywane opóźnienia i ukrywanie błędów są niedozwolone. Nieznana przyczyna trafia na listę otwartych problemów.
4. **SteamVR traktujemy tak samo.** Nie sprawdzamy jego nazwy ani wersji, żeby włączyć obejście. Pytamy, co potrafi, i używamy sposobu, który działa zawsze.
5. **Błąd zostawia ślad.** Gracz widzi, co się nie udało, a dziennik mówi dlaczego.

## Co widzi gracz

- Program sam znajduje gry we wszystkich bibliotekach Oculusa, także na innych dyskach.
- Gry są w bibliotece SteamVR z nazwą i okładką oraz w oknie na pulpicie. Meta nie zapisuje tytułów gier ze sklepu w plikach, które wolno nam czytać. Dlatego część nazw wygląda dziwnie, a gracz może je zmienić.
- Grę spoza biblioteki dodaje się przez wskazanie pliku `.exe`.
- Jedno uruchomienie daje jedną kopię gry, także po podwójnym kliknięciu. Dotyczy to uruchamiania przez OxiVR: z okna, z biblioteki SteamVR i z wiersza poleceń. Gry włączonej z aplikacji Mety albo z Eksploratora OxiVR nie pilnuje.
- Gra przeniesiona, usunięta lub zaktualizowana jest zauważana bez pomocy gracza. Okno pokazuje zmianę od razu, a biblioteka SteamVR najpóźniej po jego następnym uruchomieniu.
- Odinstalowanie cofa wszystkie zmiany w systemie. Wyjątki: dane gracza, gdy zdecyduje się je zostawić, i jedna ścieżka na liście SteamVR, gdy był wyłączony. SteamVR usunie ją przy następnym starcie. Gry działają potem tak jak przed instalacją.

Własnej zakładki w goglach nie ma, bo tę rolę pełni biblioteka SteamVR.

### Instalacja

Instalator ma jedną stronę, „Zainstalować OxiVR?”, z wersją, folderem i przyciskiem „Zainstaluj”. Jedno kliknięcie wystarcza: instalator pokazuje postęp, a potem otwiera okno OxiVR. Domyślny folder to `%LOCALAPPDATA%\Programs\OxiVR`. „Zmień…” pozwala wybrać inny, a OxiVR dostaje w nim własny folder `OxiVR`. Jeśli w wybranym miejscu nie można zapisywać, instalator prosi o inne, zanim cokolwiek zmieni.

Program jest tylko dla jednego użytkownika Windows, a instalator nigdy nie prosi o uprawnienia administratora. Dane gracza i dzienniki leżą zawsze w `%LOCALAPPDATA%\OxiVR`, bez względu na wybrany folder. Język instalator bierze z Windows.

Aktualizacja to uruchomienie nowszego instalatora. Pokazuje on starą i nową wersję, a o folder nie pyta, bo aktualizuje program tam, gdzie jest. Tę samą wersję można zainstalować ponownie. Starszą też, ale instalator pyta wtedy „Zainstalować starszą wersję?”. Gdy działa okno OxiVR albo gra, instalator prosi o ich zamknięcie i czeka. Sam niczego nie zamyka, a do tego czasu nie zmienia żadnego pliku.

Program usuwa się w „Zainstalowanych aplikacjach” Windows. Dezinstalator pyta, czy zachować dane gracza: dodane gry, ich nazwy i wybrane środowiska. Domyślna odpowiedź to „Zachowaj”. „Anuluj” przerywa całe odinstalowanie i niczego nie zmienia. Resztę swoich plików dezinstalator usuwa bez pytania.

### Przejście z Revive lub Revived

Gdy OxiVR znajdzie ślady Revive albo Revived, przy pierwszym otwarciu okna pokazuje stronę z listą zmian: które gry doda, a które wpisy usunie. Nic się nie zmienia, dopóki gracz nie kliknie „Przenieś”. Po „Nie teraz” do strony można wrócić z listy na pasku tytułu, dopóki jest co przenosić. Szczegóły są w części [Migrator](#migrator).

### Okno na pulpicie

Okno wygląda jak program z Windows 11 i ma jasny i ciemny motyw. Pokazuje półkę z okładkami, a ostatni kafelek służy do dodania gry. Znaczek na okładce mówi, że gra działa, startuje albo że nie da się jej uruchomić, na przykład przez odłączony dysk.

Kliknięcie okładki uruchamia grę. Okładka rośnie na całe okno, a na karcie widać cztery kroki startu: gra działa, dostała OxiVR, połączyła się ze środowiskiem OpenXR, pierwszy obraz trafił do gogli. Tak samo widać grę włączoną z biblioteki SteamVR, gdy otworzy się jej kafelek. Gdy start się nie uda, karta pokazuje krok, na którym się zatrzymał, przyczynę, jeśli OxiVR ją zna, i koniec dziennika. Grę można stamtąd ponowić.

Gra może też działać na monitorze, bez gogli:

- Gra, która pokazała okno i nie poprosiła o LibOVR, ma zaliczony tylko pierwszy krok. Podpowiedź mówi, że o LibOVR nie poprosiła. Jeśli zrobi to później, kroki idą dalej.
- Gra, która wczytała LibOVR, ale gra dalej na monitorze, zatrzymuje się na kroku, którego nie zrobiła.
- Obie liczą się jako działające. Ich zamknięcie z kodem 0 to zwykły koniec, a nie błąd.

Grę można z karty zabić. Dopóki nie ma okna, wystarcza jedno kliknięcie. Gdy ma okno albo obraz w goglach, potrzebne są dwa, żeby nikt nie przerwał sobie gry przypadkiem. OxiVR kończy tylko programy z folderu gry, więc SteamVR działa dalej.

### Wybór środowiska OpenXR

Obraz do gogli wysyła środowisko OpenXR, na przykład SteamVR, Virtual Desktop albo oprogramowanie Mety. Bez wyboru gry używają domyślnego środowiska Windows. W oknie można wybrać inne: wspólne dla wszystkich gier, własne dla jednej gry albo na jeden start. OxiVR niczego przy tym nie zmienia w ustawieniach Windows. Lista zawiera środowiska, które działają. Zepsute widać tylko wtedy, gdy jest wybrane, i ma ostrzeżenie.

Dwa przypadki nie słuchają tego wyboru:

- Gra włączona z biblioteki SteamVR używa SteamVR, bo gracz ma już na głowie gogle w SteamVR.
- Gra z uprawnieniami administratora używa domyślnego środowiska Windows. Tak działa program ładujący OpenXR, a okno i dziennik o tym mówią.

Ikona gogli na pasku tytułu mówi, czy gogle są podpięte. Pełna znaczy „podpięte”, przekreślona „niepodpięte”, a blada, że tego nie wiadomo. OxiVR pyta o to wspólne środowisko tylko wtedy, gdy jego program już działa, okno OxiVR jest na wierzchu i nie działa żadna gra z listy. Pytanie nie uruchamia więc SteamVR i nie przeszkadza w innym programie VR. W czasie gry zostaje ostatnia odpowiedź.

### Dzienniki

Każdy uruchomiony program ma własny dziennik. OxiVR zostawia 50 najnowszych, a starsze usuwa. Pytania o gogle mają jeden wspólny plik, `oxivr-headset.log`, który każde pytanie zapisuje od nowa. Dziennik okna notuje odpowiedź tylko wtedy, gdy się zmieni.

### Biblioteka SteamVR

Co warto wiedzieć o bibliotece SteamVR:

- Okno trzeba otworzyć raz przy działającym SteamVR. Wtedy gry trafiają do biblioteki.
- Wśród wpisów jest jeden ukryty. SteamVR uruchamia przez niego OxiVR na chwilę przy każdym swoim starcie, żeby odświeżyć listę gier.
- Na goglach Steam Frame SteamVR nie pokazuje okładek przy takich wpisach. Zmierzył to inny projekt, a my nie możemy tego zmienić.
- Po wyjściu z gry uruchomionej z biblioteki SteamVR może się zamknąć. To też zmierzył inny projekt.

## Jak to działa

Gra woła funkcje LibOVR, biblioteki Oculusa. OxiVR podstawia własną bibliotekę o tych samych funkcjach i tłumaczy wywołania na OpenXR, wspólny standard gogli VR. Obraz do gogli wysyła wybrane środowisko OpenXR.

Podmiana dzieje się w pamięci przy starcie gry. Pliki gry i Mety zostają nietknięte. Samo wskazanie grze innego folderu nie wystarczy: w sprawdzonych wersjach SDK od 1.3 do 1.55 kod wbudowany w gry sprawdza podpis pliku Mety przed wczytaniem biblioteki, a w SDK 1.64 już nie. Wersji pomiędzy nimi nie sprawdzaliśmy. Plik Mety pozostaje oryginalny, więc to sprawdzenie przechodzi, a gra dostaje potem bibliotekę OxiVR.

OxiVR uruchamia gry także wtedy, gdy oprogramowania Mety nie ma. Program startowy wskazuje wtedy grze własny folder zmienną `LIBOVR_DLL_DIR`, bo bez niej gra w ogóle nie próbowałaby wczytać biblioteki. Gra, która sprawdza podpis, bez pliku Mety i tak się nie uruchomi. Gra, która pyta usługę Mety o zakup, potrzebuje działającej usługi. OxiVR nie rusza żadnego z tych sprawdzeń.

Biblioteka środowiska OpenXR może nazywać się tak samo jak LibOVR albo sama wczytywać LibOVR; robi to środowisko Mety. Takie wczytanie OxiVR rozpoznaje po tym, kto je wywołał, i zostawia w spokoju.

OpenVR służy tylko bibliotece SteamVR: do wpisania w niej gier i do odwołania startu, który się nie udał. Program startowy podaje też SteamVR, która gra działa. Biblioteka działająca w grze używa wyłącznie OpenXR.

Gry z biblioteki Oculusa, które nie używają LibOVR, też są na liście i uruchamiają się tak samo jak inne. Przed startem nie da się poznać, czy gra użyje LibOVR. Nasza biblioteka jest więc także w takiej grze, ale nic w niej nie robi.

| Część | Zadanie |
|---|---|
| Biblioteka | Udaje LibOVR i rozmawia z OpenXR |
| Program startowy | Uruchamia grę z naszą biblioteką |
| Okno i lista gier | Znajduje gry, wpisuje je do SteamVR, wybiera środowisko, pokazuje start i błędy |
| Instalator | Instaluje, aktualizuje i usuwa OxiVR |
| Migrator | Za zgodą gracza przejmuje gry dodane w Revive lub Revived i usuwa stare wpisy |
| Gra testowa | Sprawdza bibliotekę i mierzy oryginał |

## Zakres zgodności

| Obszar | Co ma działać |
|---|---|
| Grafika | Direct3D 11, Direct3D 12, OpenGL, Vulkan |
| Warstwy | Obraz oczu, głębia, płaskie panele, walec, sześcian, warstwy przypięte do głowy |
| Podgląd | Obraz z gogli w oknie gry na monitorze |
| Ruch | Głowa, ręce, trackery, przewidywanie pozycji, środek i granice pokoju |
| Sterowanie | Kontrolery Touch, pad, wibracje stałe i z próbek |
| Dźwięk | Wskazanie grze głośników i mikrofonu gogli |
| Stan | Zdjęcie gogli, otwarte menu SteamVR, utrata połączenia, statystyki klatek |
| Wersje API | SDK 1.3–1.64, bo stare gry już się nie zmieniają |

Wobec gier OxiVR zawsze przedstawia się jako jeden konkretny zestaw: „Oculus Rift CV1” z kontrolerami Touch i trzema czujnikami. Oprogramowanie Mety tak samo przedstawia nowsze gogle grom zbudowanym z SDK do wersji 1.36. Nowszym grom podaje Rifta S lub Questa, a OxiVR upraszcza to i zawsze podaje CV1. Rozdzielczość, odświeżanie i kąty widzenia pochodzą z prawdziwych gogli. Gdy oczy mają różne kąty, oba dostają szersze pole w lustrzanym odbiciu, więc obraz nie jest przycięty.

OpenXR nie daje wszystkiego, co miał Rift. Ustalone różnice:

- Statystyki: pola znane z pomiaru w grze są prawdziwe, pozostałe mają neutralną wartość opisaną w dokumentacji OxiVR. Nie zmyślamy liczb.
- Granice pokoju: prostokąt zamiast dokładnego kształtu. Samą granicę rysuje SteamVR, więc gra nie może jej włączyć ani wyłączyć.
- Podgląd na monitorze: powstaje z warstw gry, bez menu SteamVR i granic pokoju.
- Dźwięk: gdy SteamVR nie wskaże urządzeń gogli, gra dostaje domyślne głośniki i mikrofon Windows.

Reguły przejęte z oryginału, które Revive łamał:

- Od utworzenia pierwszej tekstury gogli zegar Windows działa z dokładnością 1 ms. To ustawienie systemu, a nie przerwa w działaniu gry.
- Pytanie o stan gogli nigdy nie czeka. Grę wstrzymuje tylko czekanie na następną klatkę.
- Gra jest widoczna od razu po połączeniu z VR.
- Statystyki zaczynają się od najnowszej klatki, a każde pytanie zwraca tylko nowe. Błędny wskaźnik daje kod błędu zamiast zamknięcia gry.
- Indeks klatki 0 oznacza następną klatkę. Poza tym numer od gry to tylko etykieta: może się powtórzyć, cofnąć lub przeskoczyć, więc nie zależy od niego żaden rozmiar, licznik ani czas czekania.
- Opis ostatniego błędu jest osobny dla każdego wątku.

Przykłady rozwiązań dla wszystkich gier zamiast dawnych wyjątków:

| Znany problem | Rozwiązanie | Przyczyna |
|---|---|---|
| Ultrawings szuka słowa „Oculus” w nazwie gogli | Stała nazwa Rifta | znana |
| Stormland źle liczy głębię przy różnych polach widzenia oczu | Zawsze pola lustrzane | znana |
| Echo VR i Lone Echo pytają o obraz zbyt wcześnie | Pełne dane są gotowe, zanim gra dostanie sesję | znana |
| Defense Grid 2 nie podaje rozmiaru obrazu | Tak jak oryginał: pusty rozmiar niczego nie pokazuje, a dziennik to zapisuje | nieustalona |
| Dance Central VR wyłącza się przy pytaniu o statystyki | Liczba statystyk pochodzi z naszej kolejki (0–5), nigdy z numeru klatki podanego przez grę | prawdopodobna: numer klatki cofa się po ekranie ładowania, a Revive liczy z niego ogromną liczbę i nadpisuje pamięć |
| AirMech: Command gubi synchronizację wątków | Rytm klatek i dokładność zegara zgodne z oryginałem | nieustalona, bo nie mamy tej gry; możliwy inny rytm klatek albo zegar Windows bez dokładności 1 ms |

## Gra testowa

To osobny program w tym samym repo. Używa wszystkich publicznych funkcji LibOVR, które obsługuje OxiVR.

- Sale: obraz i warstwy, ruch, kontrolery i pad, wibracje, dźwięk, granice pokoju, sytuacje awaryjne. Każda pokazuje, co powinno się stać i co się stało.
- Tryb automatyczny przechodzi testy bez gracza i zapisuje raport z trzema wynikami: działa, nie działa, wymaga oceny człowieka.
- Tryb pomiaru działa na oprogramowaniu Mety. Zapisuje zwracane wartości, kolejność zdarzeń i czasy, a raport OxiVR jest z nimi porównywany.
- Da się wybrać bibliotekę graficzną i wersję API, którą gra udaje.
- Każdy błąd z listy 178 błędów Revived (nie jest częścią repo), który widać przez wywołania LibOVR, ma swój test. Błędy instalatora i okna mają testy przy tych częściach.

Gra testowa nie zastąpi prób na prawdziwych grach.

## Migrator

To strona w oknie OxiVR. Otwiera się sama tylko raz, gdy OxiVR znajdzie Revive, Revived albo pozostawione po nich wpisy. Najpierw pokazuje listę zmian i czeka na zgodę.

Po zgodzie robi kolejno:

1. Usuwa wpisy `hook.cmd`. Windows pyta wtedy o uprawnienia administratora. To jedyne takie pytanie, a bez wpisów `hook.cmd` nie ma go wcale. Odmowa zostawia wszystko tak, jak było.
2. Dodaje do listy gry, które mają na pulpicie skrót do Revive. Bierze nazwę ze skrótu. Pomija gry, które są już na liście, nie istnieją na dysku albo są 32-bitowe.
3. Usuwa pozycje Revive z listy SteamVR. SteamVR może się przy tym na chwilę uruchomić.
4. Proponuje odinstalowanie Revive albo Revived, jeśli Windows zna jego dezinstalator.

Zasady:

- Zmienia tylko to, co pokazał, i sprawdza to jeszcze raz tuż przed zmianą.
- Przerwane przejście można ponowić. Druga próba robi tylko to, co zostało.
- Gra znana wyłącznie z wpisu `hook.cmd` nie ma nigdzie zapisanej ścieżki. Strona pokazuje jej wpis z nazwą, a grę dodaje sam gracz.
- Gdy OxiVR działa z uprawnieniami administratora, a są pozycje do usunięcia ze SteamVR, przejście się nie zaczyna. Strona prosi wtedy o zwykłe uruchomienie okna.
- Usuniętych wpisów OxiVR nie przywraca, także przy odinstalowaniu. Mówi o tym przed zgodą.
- Nie przenosi kolorów, wyboru OpenXR/OpenVR, ustawionych ścieżek ani argumentów ze skrótów. Biblioteki Mety OxiVR znajduje sam.
- Nie rusza skrótów na pulpicie, ustawień, dzienników ani plików Revive i Revived.

## Wymagania

- Windows 11, 64 bity. Na starszym albo 32-bitowym systemie instalator odmawia. Odmawia też, gdy uruchomiono go jako administrator. Wszystkie inne braki pokazuje dopiero okno.
- Środowisko OpenXR z obsługą twoich gogli i kontrolerów. Najwięcej prób robimy na SteamVR, od wersji 2.17. Gry w bibliotece SteamVR wymagają SteamVR.
- Kupione gry. Aplikacja Mety na PC jest potrzebna, żeby je zainstalować, i grom, które sprawdzają podpis jej pliku albo pytają jej usługę o zakup.

## Poza zakresem

- Omijanie zabezpieczeń przed kopiowaniem, sprawdzania zakupu i ochrony przed oszustami. Gra, która blokuje podmianę biblioteki, trafia na [listę nieobsługiwanych](gry-nieobslugiwane.md). Lista jest dokumentem i program jej nie czyta. Gdy podmiana się nie uda, gracz widzi komunikat albo błąd na karcie w oknie, także wtedy, gdy grę włącza dopiero jej program startowy. W tym drugim przypadku gra może działać dalej bez podmiany.
- Gry 32-bitowe, OpenVR jako druga droga do gogli, Windows Mixed Reality, pilot Oculusa.
- Gry na samodzielne gogle Quest i gry SteamVR.
- Poprawianie gier, które psują się także na oprogramowaniu Mety.
- Zgodność z plikami i parametrami Revive lub Revived poza migratorem.

## Rozważone drogi

| Droga | Zaleta | Wada |
|---|---|---|
| **Od zera w Rust, tylko OpenXR (wybrana)** | Jedna biblioteka do sprawdzenia, zwykły kod bez błędów pamięci | Na początku zadziała mniej gier niż w Revived |
| Od zera, OpenXR i OpenVR | Zapasowa droga, gdy gra nie działa przez OpenXR | Prawie wszystko robi się i testuje dwa razy |
| Naprawa Revived | Najszybszy efekt | Zostają dwie biblioteki, brak testów i wyjątki dla gier |

Użytkownik wybrał pisanie od zera, brak wsparcia starego sprzętu i ustawień, brak wyjątków dla gier oraz nazwę OxiVR. Rust jest dopuszczony przez użytkownika i zaproponowany przez agenta. Agent zaproponował też brak zakładki w goglach, udawanie Rifta CV1 i pominięcie gier 32-bitowych.

## Prawo

- Repo nie zawiera kodu ani plików SDK Mety. Jego licencja pozwala na użycie z zatwierdzonym sprzętem i oprogramowaniem, chyba że dokumentacja dopuszcza więcej. Definicje funkcji i struktur piszemy sami.
- Bibliotekę Mety analizujemy tylko w zakresie potrzebnym do zgodności. Do repo trafiają opisy zachowania własnymi słowami, bez kodu i plików Mety. Prawo UE pozwala na to pod warunkami z [art. 6 dyrektywy 2009/24/WE](https://eur-lex.europa.eu/legal-content/EN/TXT/PDF/?uri=CELEX:32009L0024). Przed publikacją warto to potwierdzić z prawnikiem.
- Kod nie jest kopiowany z Revive. Gdyby jakiś fragment przeszedł, zostaje przy nim nota licencji MIT.

## Kiedy uznajemy projekt za udany

- Gra testowa przechodzi wszystkie testy automatyczne w każdej obsługiwanej bibliotece graficznej.
- W wersji 1.0 gry z uzgodnionej listy działają co najmniej tak dobrze jak w Revived przez OpenVR. „Działa” znaczy: startuje, ma poprawny obraz w obu oczach, sterowanie i dźwięk oraz przechodzi 30 minut bez zamknięcia. Gra z nieznaną przyczyną błędu trafia na jawną listę i nie wstrzymuje wydania.
- W kodzie nie ma warunku zależnego od nazwy gry, a przerwy czasowe wynikają tylko z API.
- Po odinstalowaniu nie ma śladów OxiVR w systemie. Wyjątki: dane gracza, gdy zdecyduje się je zostawić, i jedna ścieżka na liście SteamVR, gdy był wyłączony. SteamVR usunie ją przy następnym starcie.

## Ryzyka

- Analiza biblioteki Mety dała reguły, ale nie wszystkie czasy. Tylko na prawdziwym sprzęcie da się sprawdzić chwilę zmiany widoczności gry, położenie głowy po utracie śledzenia i limit wibracji 2,5 s. Przyczyna w Dance Central VR jest prawdopodobna, ale potwierdzi ją dopiero uruchomienie gry. Przyczyna w AirMech jest nieznana.
- Obraz, wibracje i prawdziwe gry musi sprawdzić człowiek z Windows i goglami.
- Nie wiadomo jeszcze, czy testy automatyczne dadzą się uruchamiać na GitHubie z udawanymi goglami.
- Program antywirusowy może blokować podmianę biblioteki przy starcie gry.
- Nie wiadomo, które dodatki OpenXR daje SteamVR. Od tego zależą głębia, dźwięk i statystyki. Granica 2.17 to przyjęte minimum, żeby nie wspierać starszych wydań.

## Otwarte sprawy

1. Lista prawdziwych gier do sprawdzenia i osoby, które je mają.
2. Licencja OxiVR: rozstrzygnięte, MIT.

## Zostawione wykonawcy

Podział kodu, biblioteki Rusta, wygląd okna, format dziennika i raportu, sposób podmiany biblioteki w pamięci, kolejność prac.
