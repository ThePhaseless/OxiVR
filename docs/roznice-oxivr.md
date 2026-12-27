# Różnice między OxiVR a oprogramowaniem Mety

Stan: etap 6. Punktem odniesienia jest biblioteka Mety w wersji 210, opisana w [zachowanie-libovr.md](zachowanie-libovr.md). Etapy M1–M8 opisuje [plan-etap-1.md](plan-etap-1.md), a etapy 2–6 dokładniej [plan-etap-2.md](plan-etap-2.md), [plan-etap-3.md](plan-etap-3.md), [plan-etap-4.md](plan-etap-4.md), [plan-etap-5.md](plan-etap-5.md) i [plan-etap-6.md](plan-etap-6.md).

Kolumna „Do kiedy” mówi, co dalej z różnicą:

- **etap nieustalony**: plan nie mówi, kiedy się nią zajmiemy.
- **stała**: zostaje, bo tak wybraliśmy albo OpenXR nie daje innej możliwości.
- **oryginał nieznany**: nie wiemy, co robi biblioteka Mety, więc przyjęliśmy bezpieczne zachowanie. Zmienimy je, gdy poznamy oryginał.

## Czego jeszcze nie ma

9 funkcji zwraca -1009 z tekstem „is not supported” i zostawia wpis w dzienniku. O siedmiu mówią dwa pierwsze wiersze tabeli. Pozostałe dwie, `ovr_EnumerateInstanceExtensionProperties` i `ovr_GetInstanceProcAddr`, dają -1009 także w oryginale, więc nie są różnicą.

| Różnica | Do kiedy |
|---|---|
| `ovr_SetExternalCameraProperties` z poprawnymi argumentami. Oryginał wysyła ustawienia kamery do swojej usługi. | etap nieustalony |
| Dłonie bez kontrolerów (`ovr_GetCurrentHandInputState`, `ovr_GetHandPose`, `ovr_GetHandSkeleton`, `ovr_GetHandMesh`) i funkcje wewnętrzne `ovr_Lookup` i `ovr_QueryDistortion`. Funkcje dłoni dają -1009 także w oryginale, gdy gogle nie są połączone przez Link. | etap nieustalony |
| `ovr_SetClientColorDesc` sprawdza argumenty i zwraca 0, ale niczego nie zmienia w obrazie | stała |
| Właściwości, których wartości w oryginale nie znamy (na przykład `TextureSwapChainDepth`, `PixelPersistence`, `DK2Latency`), dają wartość domyślną podaną przez grę, bez błędu | stała |
| Ustawienia zapisane przez `ovr_SetInt`, `ovr_SetFloat` i podobne funkcje można odczytać, ale nie zmieniają one obrazu | stała |

## Zestaw i start

| Różnica | Do kiedy |
|---|---|
| Zawsze „Oculus Rift CV1”. Oryginał podaje grom z SDK 1.37 i nowszym prawdziwy lub inny model. | stała |
| Identyfikator producenta i produktu, numer seryjny i wersja oprogramowania gogli są zerowe lub puste, `AvailableHmdCaps` i `DefaultHmdCaps` też. Numery prawdziwego Rifta byłyby zmyślone. | stała |
| `MaxEyeFov` jest równe `DefaultEyeFov` dla każdej wersji SDK. Oryginał robi tak tylko dla SDK starszych niż 1.17. | stała |
| Oba oczy dostają pola widzenia w lustrzanym odbiciu, a gdy się różnią, szersze z dwóch | stała |
| Liczba pikseli na tangens kąta to większa z wartości obu oczu. Oryginał też podaje jedną parę dla obu oczu. | stała |
| `ovr_GetHmdDesc` bez sesji zapamiętuje wynik do następnego udanego `ovr_Create`, które go zastępuje. Oryginał pyta za każdym razem. Gdy gogli nie ma, opis jest pusty, tak jak w oryginale. | stała |
| Odległość oczu jest taka, jaką podaje OpenXR. Oryginał przyjmuje tylko 50–80 mm, a zamiast innej bierze 63,5 mm. | stała |
| Zdarzenie `OculusHMDConnected` w grze uruchomionej przez OxiVR zawsze mówi, że gogle są podłączone. Korzysta z niego `ovr_Detect` wbudowane w grę. Brak gogli widać dopiero w `ovr_Create`, które zwraca -1007. | stała |
| `ovr_Create` nie czeka 500 ms na gogle. Gdy gogle są, a środowisko OpenXR nie zaczyna sesji, czeka na nią do 30 s i zwraca -1006. | stała |
| `ovr_Create` z pustym wskaźnikiem na sesję zwraca -1005, a pusty wskaźnik na LUID pomija. Oryginał zamyka grę. | stała |
| `ovr_Initialize` nie sprawdza wersji Windows (-3005) ani pulpitu zdalnego (-3024) | stała |
| `ovr_Initialize` z flagą `ovrInit_Debug` zwraca -3003, gdy nie ma środowiska OpenXR. Oryginał zwraca wtedy 0, a błąd daje dopiero `ovr_Create`. | stała |
| Teksty, które dostaje funkcja dziennika podana w `ovr_Initialize`, są nasze. Wątek, poziomy i koniec wywołań są takie jak w oryginale. | stała |
| Funkcja dziennika może wołać LibOVR także podczas `ovr_Shutdown`. Oryginał może się wtedy zawiesić. | stała |
| `ovr_Shutdown` kończy też sesję, której gra nie usunęła. Późniejsze wywołania z tą sesją dają -1002. Oryginał zostawia ją w stanie utraty usługi. | stała |

## Stan sesji

| Różnica | Do kiedy |
|---|---|
| `HmdMounted` ma wartość 1, gdy sesja się zaczyna, aż do jej pierwszej klatki, a po utracie obrazu jest takie jak `HmdPresent`. OpenXR mówi, czy gracz ma gogle na głowie, tylko podczas działającej sesji. Gra, która czeka na `HmdMounted`, inaczej nigdy nie wysłałaby klatki. Oryginał cały czas pyta czujnik. | stała |
| Gdy środowisko OpenXR nie zna czujnika założenia gogli (`XR_EXT_user_presence`), `HmdMounted` jest zawsze takie jak `HmdPresent` | stała |
| `OverlayPresent` ma wartość 1 zawsze, gdy gra jest widoczna bez `HasInputFocus`, także po zdjęciu gogli. OpenXR nie podaje, dlaczego gra straciła sterowanie. | stała |
| `IsVisible` jest prawdą, dopóki sesja OpenXR potrzebuje klatek, żeby ruszyć, także po ponownym starcie. Bez tego gra czekająca na `IsVisible` zostałaby z czarnym obrazem. | stała |
| `ovr_GetSessionStatus` sam kończy sesję OpenXR, którą zatrzymał system. Dzięki temu wraca też gra, która w tym czasie tylko pyta o stan. Funkcja nadal nie czeka na klatkę. | stała |
| `ShouldRecenter` ma zawsze wartość 0. W oryginale ustawia je tylko aplikacja Mety. | stała |
| `DepthRequested` ma zawsze wartość 0. W oryginale ustawia je tylko aplikacja Mety. | stała |

## Utrata gogli i środowiska OpenXR

| Różnica | Do kiedy |
|---|---|
| Odłączenie gogli widać dopiero wtedy, gdy środowisko OpenXR zgłosi utratę sesji. W oryginale `HmdPresent` zmienia się od razu. | stała |
| Po utracie obrazu `IsVisible` ma wartość 1, także gdy gra była wcześniej ukryta. Wyjątkiem jest gra z `ovrInit_Invisible`, której gracz nie widział. Oryginał zostawia ostatnią wartość. Gra, która wysyła klatki tylko wtedy, gdy ją widać, dowiaduje się o utracie z kodu następnej klatki, więc przy wartości 0 zostałaby na zawsze z czarnym obrazem. | stała |
| Po utracie obrazu `HasInputFocus` ma wartość 0, bo dane kontrolerów już nie przyjdą. Oryginał zostawia ostatnią wartość. | stała |
| `ovr_EndFrame` zgłasza utratę (-6000) od razu. W oryginale pierwsza klatka po utracie zwraca jeszcze 0, bo usługa odpowiada później. | stała |
| Kod -1006 dostaje tylko wywołanie, które samo wykryje, że środowisko OpenXR zniknęło. Gdy środowisko zapowie swój koniec, wywołania klatek dają od razu -6000. | stała |
| Po utracie obrazu pozycje głowy i oczu zostają ostatnie znane, granicy pokoju nie ma (1001), a siatka pokazuje całe pole widzenia. Oryginał odpowiada wtedy nadal na podstawie danych, które ma. OpenXR nie pozwala pytać utraconej sesji. | stała |
| Gdy obraz przepadnie podczas tworzenia pierwszej tekstury, wywołania przycisków, pozycji urządzeń, wibracji i granic też dają -6000. Nie ma już wtedy sesji OpenXR, którą można pytać. | stała |

## Klatki i statystyki

| Różnica | Do kiedy |
|---|---|
| Rytm klatek ustala środowisko OpenXR, a nie wzór Mety z wygładzonym czasem procesora i karty | stała |
| Przewidywany czas klatki pochodzi z OpenXR i jest liczony od nowa przy każdym pytaniu. Oryginał pamięta wyniki dla ostatnich 8 numerów. | stała |
| Gdy sesja jest zatrzymana, gra dostaje klatki w dotychczasowym rytmie, a obraz przepada | stała |
| Statystyki mają jeden wpis na klatkę zakończoną przez grę, a nie na każde odświeżenie gogli | stała |
| Prawdziwe są numery odświeżeń i klatek, liczba pominiętych klatek i czas procesora gry. Oba pola `CompositorCpuStartToGpuEndElapsedTime` i `CompositorGpuEndToVsyncElapsedTime` mają wartość -1, skala wydajności 1, a reszta 0. | stała |
| Pusty wskaźnik w `ovr_GetPerfStats` daje -1005 dla każdej wersji SDK. Oryginał przy SDK starszym niż 1.14 zamyka grę. | stała |

## Ruch

| Różnica | Do kiedy |
|---|---|
| Pozycję w przyszłości przewiduje środowisko OpenXR. Limit 0,25 s jest taki sam, ale nie ma dodatkowego ograniczenia dla prawie nieruchomych gogli. | stała |
| Czas zapisany przy pozycji to czas, o który pytała gra, po ograniczeniu. Oryginał liczy go od ostatniej próbki czujnika. | stała |
| Przyspieszenia mają zawsze wartość 0, bo OpenXR ich nie podaje | stała |
| Głowa po utracie śledzenia zostaje w ostatniej pozycji ze stanem 0 | oryginał nieznany |
| Bez `HasInputFocus` obie dłonie mają pozycję neutralną i stan 0 w każdej grze, także uruchomionej z `ovrInit_FocusAware` lub `ovrInit_Invisible`. Oryginał tym grom zostawia dłonie, ale OpenXR nie daje wtedy danych kontrolerów. | stała |
| `ovr_GetDevicePoses` i `ovr_GetTrackingState` bez `HasInputFocus` zawsze podają prawdziwą pozycję głowy. W oryginale jest tak samo, dopóki aplikacja Mety nie zabroni tego danej grze. | stała |
| `ovr_GetDevicePoses` z pustą listą urządzeń zwraca -1005. Oryginał zamyka grę. | stała |
| Środek pokoju na podłodze też przesuwa się po wycentrowaniu widoku w menu systemu, nawet gdy środowisko OpenXR przesuwa wtedy tylko środek na wysokości oczu | stała |
| Gdy środowisko OpenXR nie zna podłogi, przyjmujemy ją 1,675 m poniżej oczu | stała |
| Sztuczne czujniki stoją w pokoju na wysokości oczu. Stoją w miejscu tak jak w oryginale, ale jego wysokości nie znamy. | oryginał nieznany |

## Kontrolery i wibracje

| Różnica | Do kiedy |
|---|---|
| Oba kontrolery Touch liczą się jako podłączone, dopóki OpenXR pierwszy raz nie odpowie, czy są. Odpowiada dopiero, gdy gra ma `HasInputFocus`. Bez niego zostaje ostatnia znana odpowiedź. Oryginał zna kontrolery od razu po `ovr_Create`. | stała |
| Wskazywanie palcem i kciuk w górę kończą się dopiero, gdy palec dotknie przycisku. W oryginale wystarczy, że się zbliży. | stała |
| Pola `NoDeadzone` są takie same jak `Raw`, a czas stanu przycisków to bieżący czas. Oryginał wygładza wartości analogowe i podaje czas próbki czujnika. | stała |
| Gra uruchomiona z `ovrInit_Invisible` nie dostaje bez `HasInputFocus` danych z kontrolerów Touch: `ovr_GetInputState` zwraca 0 i same zera, także dla wskazywania i kciuka w górę. Nie działają też jej wibracje, stałe i z próbek, a funkcje próbek zwracają 1002. OpenXR nie daje wtedy danych i pomija wibracje. Oryginał obsługuje taką grę normalnie. | stała |
| Wibracje z próbek mają dokładność jednej klatki. Zaczynają się przy następnym `ovr_EndFrame`, a impuls krótszy od klatki trwa całą klatkę. | stała |
| Limit 2,5 s wibracji pada sprawdzamy przy najbliższym wywołaniu, które kończy klatkę albo pyta o stan sesji lub przyciski. Gdy gra długo nie wywołuje żadnego z nich, pad wibruje dłużej. | stała |
| Pilota Oculus Remote nigdy nie ma | stała |
| `ovr_GetControllerPositionUncertainty` podaje dla podłączonego kontrolera zawsze 0, bo OpenXR nie zna tej wartości | stała |

## Granice pokoju i dźwięk

| Różnica | Do kiedy |
|---|---|
| Granica pokoju jest prostokątem, takim samym dla obu rodzajów granicy. OpenXR podaje tylko prostokąt. | stała |
| `ovr_RequestBoundaryVisible` nie pokazuje granicy. O tym, kiedy ją widać, decyduje środowisko OpenXR. | stała |
| Głośniki i mikrofon to domyślne urządzenia Windows. W oryginale wybiera je aplikacja Mety. | stała |
| Pusty wskaźnik na wynik w funkcjach dźwięku daje -1005. Oryginał zamyka grę. | stała |
| `ovr_ReadWavFromBuffer` czyta dane tylko do końca bufora, nawet gdy nagłówek podaje większy rozmiar. Oryginał czyta dalej. | stała |

## Tekstury

| Różnica | Do kiedy |
|---|---|
| `ProtectedContent` zawsze daje -6005. Oryginał przyjmuje je, gdy monitor i karta obsługują HDCP. | stała |
| Uchwyt usuniętej tekstury daje -1005, a `ovr_DestroyTextureSwapChain` go pomija. Oryginał korzysta z niego mimo to i może zamknąć grę. | stała |
| `ovr_CommitTextureSwapChain` zwraca -6001 tylko dla tekstury statycznej, którą pokazała już jakaś klatka. Kolejka innych tekstur się nie zapełnia: dwa zatwierdzenia w jednej klatce pokazują drugie z nich. | stała |

To nie jest różnica: tekstura głębi z flagą `DepthStencil` nie ma ustalonego formatu (jest „typeless”) i u nas, i u Mety. Gra musi podać format, gdy tworzy widok głębi. Pusty opis widoku nie działa w żadnej z bibliotek.

## Direct3D 12, OpenGL i Vulkan

| Różnica | Do kiedy |
|---|---|
| Obraz gry w Direct3D 12, OpenGL i Vulkan jest raz na klatkę kopiowany na karcie do naszych tekstur. W oryginale gra rysuje od razu w teksturach biblioteki. | stała |
| Gdy sterownik OpenGL lub Vulkan nie potrafi udostępnić jednej tekstury albo wszystkich, ich obraz idzie przez pamięć komputera. To działa wolniej, a powód jest w dzienniku. Oryginał odrzuca taką grę. | stała |
| Pierwsze użycie OpenGL lub Vulkana sprawdza raz, czy działa wspólna synchronizacja z Direct3D 11. Przy zepsutym sterowniku trwa to do 5 s. | stała |
| Błąd przy kopiowaniu obrazu do podglądu gry w Direct3D 12, OpenGL lub Vulkan nie psuje klatki. Gogle mają już swój obraz, podgląd zostaje przy ostatnim, a błąd jest w dzienniku. | oryginał nieznany |
| Gra w Vulkanie na innej karcie niż ta, do której podłączone są gogle, działa przez pamięć komputera albo wcale, zależnie od sterownika. Oryginał daje -1009 lub -1015. | stała |
| Bez bieżącego kontekstu OpenGL utworzenie tekstury i klatka z nowym obrazem dają -3000, a usuwanie pomija sprzątanie w OpenGL. Oryginał zamyka grę. | stała |
| Stan OpenGL po naszych wywołaniach jest zawsze taki jak przed nimi. Oryginał na kartach AMD zostawia go zmienionego. | stała |
| Tekstura OpenGL lub Vulkan ma dokładnie taki format i tyle próbek, ile chciała gra. Gdy sterownik Vulkan ich nie ma, gra dostaje -1009. Oryginał na kartach AMD podaje dla części tekstur 1 próbkę i format D32 oraz gubi szablon („stencil”) lub kanał alfa. | stała |
| Tekstury sześcienne w Vulkanie pozwalają utworzyć widok sześcienny. Oryginał nie ustawia potrzebnej do tego flagi. | stała |
| Funkcja, która pobiera teksturę dla innego API niż to, w którym powstała, daje -1005. Oryginał zamyka grę albo daje teksturę, z której gra nie może skorzystać. | stała |
| `ovr_SetSynchronizationQueueVk` można wywołać przed `ovr_GetSessionPhysicalDeviceVk`. Oryginał zamyka wtedy grę. | stała |
| Z głębi z wieloma próbkami na piksel pokazujemy jedną próbkę, tę samą co oryginał, tylko w Direct3D 11 i w Vulkanie. W Direct3D 12 bierzemy najmniejszą wartość, a w OpenGL próbkę wybiera sterownik. | stała |

## Warstwy

| Różnica | Do kiedy |
|---|---|
| Wszystkie warstwy łączymy w jeden obraz na oko. Gdy klatka się spóźni, panele w świecie poprawia tylko obrót. Oryginał poprawia też ich przesunięcie. | stała |
| Warstwa przypięta do głowy obok innych warstw podąża za głową tylko w rytmie klatek gry, więc może drżeć, gdy klatki się spóźniają. Klatek, w których wszystkie warstwy są przypięte do głowy, to nie dotyczy. | stała |
| Warstwa `Direct` jest pokazywana bez zniekształcenia, na całym polu widzenia oka. W oryginale gra podaje w niej obraz już zniekształcony pod soczewki. | stała |
| Nieopisane typy warstw 9 i 12 dają -1005, a nieopisane flagi są pomijane. Oryginał te typy przyjmuje. | stała |
| Tekstura złego rodzaju w warstwie, na przykład sześcienna w panelu, niczego nie pokazuje | oryginał nieznany |
| Głębię odczytujemy z jednego punktu tekstury, bez wygładzania | stała |
| Walec z początkiem obrazu w lewym dolnym rogu i z wycinkiem tekstury pokazuje cały wycinek, jak inne warstwy. Oryginał źle liczy przesunięcie i pokazuje tylko jego część. | stała |
| Kilka warstw `EyeFovMultires` w jednej klatce działa jednocześnie | stała |
| Zerowy obrót warstwy zmienia się w neutralny, a nieliczbowe położenie warstwy oka w zero. OpenXR odrzuciłby klatkę z taką pozycją. | oryginał nieznany |
| Pusta lista warstw z liczbą większą od 0 daje -1005. Oryginał zamyka grę. | stała |

## Podgląd na monitorze i siatka pola widzenia

| Różnica | Do kiedy |
|---|---|
| `PostDistortion` i `ovr_CreateMirrorTextureDX` dają płaski obraz. Oryginał pokazuje w nich obraz zniekształcony pod soczewki. | stała |
| Opcje podglądu, które dodają warstwy systemu (0x08, 0x10 i 0x20), niczego nie dodają | stała |
| Nieudane utworzenie podglądu nie wiąże sesji z urządzeniem graficznym gry | stała |
| Kształty siatki pochodzą z maski, którą podaje środowisko OpenXR, a `VisibleRectangle` liczymy sami. Bez maski widoczne jest całe pole. | stała |
| Gdy gra podaje w `HmdToEyeRotation` inny obrót niż prawdziwy obrót oka, siatka jest do niego przeliczana. Oryginał pomija ten obrót. Na goglach z obróconymi ekranami siatka zasłoniłaby wtedy widoczne części obrazu. | stała |
