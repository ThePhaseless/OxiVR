# Różnice między OxiVR a oprogramowaniem Mety

Stan: etap 1. Punktem odniesienia jest biblioteka Mety w wersji 210, opisana w [zachowanie-libovr.md](zachowanie-libovr.md). Etapy M1–M8 opisuje [plan-etap-1.md](plan-etap-1.md).

Kolumna „Do kiedy” mówi, co dalej z różnicą:

- **M2–M5**: ten etap ją usuwa albo rozstrzyga.
- **etap nieustalony**: plan nie mówi, kiedy się nią zajmiemy.
- **stała**: zostaje, bo tak wybraliśmy albo OpenXR nie daje innej możliwości.
- **oryginał nieznany**: nie wiemy, co robi biblioteka Mety, więc przyjęliśmy bezpieczne zachowanie. Zmienimy je, gdy poznamy oryginał.

## Czego jeszcze nie ma

61 funkcji zwraca -1009 z tekstem „is not supported yet” i zostawia wpis w dzienniku. Pierwsze cztery wiersze tabeli mówią, które to są.

| Różnica | Do kiedy |
|---|---|
| Podgląd na monitorze i siatka pola widzenia | M2 |
| Przyciski (`ovr_GetInputState`), wibracje, dźwięk, granice pokoju, środek pokoju | M3 |
| Tekstury OpenGL i Vulkan. Kolejka Direct3D 12 w `ovr_CreateTextureSwapChainDX` też daje -1009. | M4 |
| Kamery zewnętrzne, aplikacje hybrydowe, dłonie, rozszerzenia i funkcje spoza publicznych nagłówków | etap nieustalony |
| Funkcje pomocnicze, które gra zwykle ma wbudowane (macierze, pozycje oczu, `ovrPosef_FlipHandedness`), zwracają zera albo pozycję neutralną i ustawiają ostatni błąd -1009 | M3 |
| Właściwości sesji (`ovr_GetInt`, `ovr_SetFloat` i podobne): odczyt zwraca wartość domyślną podaną przez grę, zapis zwraca fałsz | M3 |
| `ovr_IsExtensionSupported` zawsze odpowiada „nie”, `ovr_GetHmdColorDesc` zwraca zera | etap nieustalony |

## Zestaw i start

| Różnica | Do kiedy |
|---|---|
| Zawsze „Oculus Rift CV1”. Oryginał podaje grom z SDK 1.37 i nowszym prawdziwy lub inny model. | stała |
| Identyfikator producenta i produktu, numer seryjny i wersja oprogramowania gogli są zerowe lub puste, `AvailableHmdCaps` i `DefaultHmdCaps` też. Numery prawdziwego Rifta byłyby zmyślone. | stała |
| `MaxEyeFov` jest równe `DefaultEyeFov` dla każdej wersji SDK. Oryginał robi tak tylko dla SDK starszych niż 1.17. | stała |
| Oba oczy dostają pola widzenia w lustrzanym odbiciu, a gdy się różnią, szersze z dwóch | stała |
| Liczba pikseli na tangens kąta to większa z wartości obu oczu. Oryginał też podaje jedną parę dla obu oczu. | stała |
| Gogle z obróconymi ekranami i SDK starsze niż 1.17: `DefaultEyeFov` to najmniejsze proste pole, które obejmuje obrócone. W SDK 1.17 i nowszych tak samo liczy stara wersja `ovr_GetRenderDesc`. Nie znamy dokładnego wzoru Mety. | oryginał nieznany |
| `ovr_GetHmdDesc` bez sesji zapamiętuje wynik do `ovr_Shutdown`. Brak gogli nie jest zapamiętywany. | stała |
| `ovr_Detect` odpowiada od razu i nie używa podanego limitu czasu | M3 |
| `ovr_Create` nie czeka 500 ms na gogle. Gdy gogle są, a środowisko OpenXR nie zaczyna sesji, czeka na nią do 30 s i zwraca -1006. | stała |
| Drugie `ovr_Create` przy żywej sesji zwraca -1015 | oryginał nieznany |
| `ovr_Create` z pustym wskaźnikiem na sesję zwraca -1005, a pusty wskaźnik na LUID pomija. Oryginał zamyka grę. | stała |
| `ovr_Initialize` nie sprawdza wersji Windows (-3005) ani pulpitu zdalnego (-3024) | stała |
| Funkcja dziennika podana w `ovr_Initialize` jest przyjmowana, ale nie wywoływana. W dzienniku jest wpis, że gra ją podała. | M5 |

## Stan sesji

| Różnica | Do kiedy |
|---|---|
| `HmdMounted` jest zawsze takie jak `HmdPresent`, więc zdjęcie gogli nie jest tu widoczne | M5 |
| `IsVisible` jest prawdą, dopóki sesja OpenXR potrzebuje klatek, żeby ruszyć, także po ponownym starcie. Bez tego gra czekająca na `IsVisible` zostałaby z czarnym obrazem. | stała |
| `ovr_GetSessionStatus` sam kończy sesję OpenXR, którą zatrzymał system. Dzięki temu wraca też gra, która w tym czasie tylko pyta o stan. Funkcja nadal nie czeka na klatkę. | stała |
| `ShouldRecenter` ma zawsze wartość 0 | M3 |
| `DepthRequested` ma zawsze wartość 0 | M2 |

## Klatki i statystyki

| Różnica | Do kiedy |
|---|---|
| Rytm klatek ustala środowisko OpenXR, a nie wzór Mety z wygładzonym czasem procesora i karty | stała |
| Przewidywany czas klatki pochodzi z OpenXR i jest liczony od nowa przy każdym pytaniu. Oryginał pamięta wyniki dla ostatnich 8 numerów. | stała |
| Gdy sesja jest zatrzymana, gra dostaje klatki w dotychczasowym rytmie, a obraz przepada | stała |
| `ovr_BeginFrame` przed utworzeniem pierwszej tekstury od razu zwraca -1004, tak jak `ovr_WaitToBeginFrame`. Inaczej czekałoby 30 s i na stałe straciło obraz. | oryginał nieznany |
| Statystyki mają jeden wpis na klatkę zakończoną przez grę, a nie na każde odświeżenie gogli | stała |
| Prawdziwe są numery odświeżeń i klatek, liczba pominiętych klatek i czas procesora gry. Oba pola `CompositorCpuStartToGpuEndElapsedTime` i `CompositorGpuEndToVsyncElapsedTime` mają wartość -1, skala wydajności 1, a reszta 0. | stała |
| Pusty wskaźnik w `ovr_GetPerfStats` daje -1005 dla każdej wersji SDK. Oryginał przy SDK starszym niż 1.14 zamyka grę. | stała |

## Ruch

| Różnica | Do kiedy |
|---|---|
| Pozycję w przyszłości przewiduje środowisko OpenXR. Limit 0,25 s jest taki sam, ale nie ma dodatkowego ograniczenia dla prawie nieruchomych gogli. | stała |
| Czas zapisany przy pozycji to czas, o który pytała gra, po ograniczeniu. Oryginał liczy go od ostatniej próbki czujnika. | stała |
| Przyspieszenia mają zawsze wartość 0, bo OpenXR ich nie podaje | stała |
| `CalibratedOrigin` jest zawsze pozycją neutralną | M3 |
| Pozycja dłoni to `aim` z OpenXR. Dokładne przesunięcie względem dłoni w LibOVR zmierzymy na goglach. | M3 |
| Głowa po utracie śledzenia zostaje w ostatniej pozycji ze stanem 0 | oryginał nieznany |
| Bez `HasInputFocus` obie dłonie mają pozycję neutralną i stan 0 w każdej grze, także uruchomionej z `ovrInit_FocusAware` lub `ovrInit_Invisible`. Oryginał tym grom zostawia dłonie, ale OpenXR nie daje wtedy danych kontrolerów. | stała |
| `ovr_GetDevicePoses` bez `HasInputFocus` nadal podaje prawdziwą pozycję głowy. Oryginał może podać neutralną, ale zależy to od nieznanej nam wartości z jego usługi. | oryginał nieznany |
| `ovr_GetDevicePoses` z pustą listą urządzeń zwraca -1005. Oryginał zamyka grę. | stała |
| `ovr_GetConnectedControllerTypes` zwraca 0, dopóki gra nie utworzy tekstury i nie dostanie `HasInputFocus`, oraz zawsze, gdy go nie ma. Oryginał zna kontrolery od razu po `ovr_Create`. | M3 |
| Gdy środowisko OpenXR nie zna podłogi, przyjmujemy ją 1,675 m poniżej oczu | stała |
| Sztuczne czujniki mają te same pozycje przy środku na wysokości oczu i na podłodze | oryginał nieznany |

## Tekstury

| Różnica | Do kiedy |
|---|---|
| Format koloru, którego nie zna środowisko OpenXR, daje -1009 z nazwą formatu | M2 |
| Formaty skompresowane, tekstury sześcienne i `ProtectedContent` dają -1009 | M2 |
| `AutoGenerateMips` jest przyjmowane, ale widać tylko największy poziom tekstury | M2 |
| Z tablicy tekstur oba oczy pokazują warstwę 0, a pozostałe nigdy nie są widoczne | M2, oryginał nieznany |
| Drugie urządzenie Direct3D 11 w tej samej sesji daje -1009, także gdy gra usunęła już wszystkie tekstury pierwszego | M2, oryginał nieznany |
| Liczba próbek mniejsza niż 1 i ujemna liczba poziomów dają -1005. W oryginale takiego sprawdzenia nie znaleźliśmy. | stała |
| Uchwyt usuniętej tekstury daje -1005, a `ovr_DestroyTextureSwapChain` go pomija. Oryginał korzysta z niego mimo to i może zamknąć grę. | stała |
| `ovr_CommitTextureSwapChain` nigdy nie zwraca -6001, bo nasza kolejka się nie zapełnia. Dwa zatwierdzenia w jednej klatce pokazują drugie z nich. | stała |

To nie jest różnica: tekstura głębi nie ma ustalonego formatu (jest „typeless”) i u nas, i u Mety. Gra musi podać format, gdy tworzy widok głębi. Pusty opis widoku nie działa w żadnej z bibliotek.

## Warstwy

| Różnica | Do kiedy |
|---|---|
| Panel, walec, sześcian, `EyeMatrix`, `EyeFovMultires` i początek obrazu w lewym dolnym rogu dają -1009 | M2 |
| Tekstury głębi w `EyeFovDepth`: sprawdzamy tylko, czy lewa jest podana. Obraz powstaje bez głębi. | M2 |
| Flaga `HighQuality` nic nie zmienia | etap nieustalony |
| `ovrViewScaleDesc` jest przyjmowane, ale nieużywane, bo każda warstwa oczu ma własne pozycje | stała |
| Pozycja oka z obrotem o złej długości jest poprawiana. Zerowy lub nieliczbowy obrót zmienia się w neutralny, a nieliczbowe położenie w zero. OpenXR odrzuciłby taką klatkę. | oryginał nieznany |
| Obszar obrazu o zerowym rozmiarze oznacza całą teksturę. Obszar wystający poza nią jest przycinany, a leżący całkiem poza nią daje -1005. | oryginał nieznany |
| Pusta lista warstw z liczbą większą od 0 daje -1005. Oryginał zamyka grę. | stała |
