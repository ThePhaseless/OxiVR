# Zachowania OxiVR i ich testy

Lista zbiera rodzaje zachowań, które gra widzi przez LibOVR, i testy, które je sprawdzają. Dwie ostatnie tabele robią to samo dla listy gier, ich uruchamiania i biblioteki SteamVR oraz dla instalatora i przejścia z Revive. Co dokładnie robi biblioteka Mety, opisuje [zachowanie-libovr.md](zachowanie-libovr.md), a czym OxiVR się od niej różni, [roznice-oxivr.md](roznice-oxivr.md). Skąd OxiVR zna gry gracza, mówi [biblioteki-gier.md](biblioteki-gier.md).

Jak czytać kolumnę „Testy”:

- `core/…` i `picture/…` to grupy testów gry testowej. GitHub Actions uruchamia je na udawanych goglach we wszystkich czterech bibliotekach graficznych. Grupy z nazwą biblioteki działają tylko w niej.
- `swap::…`, `library::…`, `window::…`, `takeover::…`, `install::…`, `xr::…`, `runtime::…` i `graphics::…` to testy całości z `crates/oxivr-testgame/tests/e2e`. Testy `library::…` i `window::…` biorą zmyślone biblioteki gier i zmyślony SteamVR. Testy `window::…` i `runtime::…` używają okna tak jak gracz, a `runtime::…` uruchamiają z niego gry na udawanych goglach. Testy `takeover::…` sprawdzają w oknie przejście ze zmyślonego Revive. Testy `install::…` uruchamiają prawdziwy instalator i dezinstalator.
- Pozostałe nazwy to testy pojedynczych reguł. Pierwsza część nazwy to plik.
- „człowiek” oznacza, że resztę może ocenić tylko osoba w goglach albo z prawdziwą kartą graficzną. Kroki są w [README](../README.md#próba-na-goglach), a dla dwóch ostatnich tabel w [próbie listy gier](../README.md#próba-listy-gier) i [próbie instalatora](../README.md#próba-instalatora).

Test `every_behaviour_names_its_tests` pilnuje, żeby każda nazwa z listy istniała i żeby żaden wiersz nie był pusty.

## Wczytanie biblioteki

| Zachowanie | Testy |
|---|---|
| Gra dostaje OxiVR zamiast pliku Mety, a sam plik zostaje bez zmian | `swap::swap_works`, `swap::without_launcher_fails` |
| Podmiana działa dla każdego sposobu wczytania biblioteki i nie rusza innych bibliotek | `swap::swap_works`, `names::libovr_names`, `names::other_names` |
| Gra uruchomiona przez inny program też dostaje OxiVR | `swap::follows_children` |
| Ścieżki z polskimi i obcymi znakami, spacje i cudzysłowy w argumentach | `swap::unicode_path_and_quotes`, `xr::core_minor_64` |
| Wykrywanie gogli wbudowane w grę | `swap::swap_works`, `swap::games_see_a_headset`, `names::event_names` |
| Biblioteka ma wszystkie funkcje oryginału, a ich dane mają te same rozmiary | `swap::swap_works`, `abi::every_function_type_names_an_export`, `abi::basic_layouts`, `abi::headset_and_tracking_layouts`, `abi::frame_layouts`, `abi::mirror_and_stencil_layouts`, `abi::haptics_boundary_and_audio_layouts` |
| Biblioteka działa bez doinstalowanych składników Visual C++ | `swap::no_vc_runtime_needed` |

## Start, wersje, błędy i dziennik

| Zachowanie | Testy |
|---|---|
| Start z poprawnymi, złymi i pustymi parametrami | `core/init` |
| Drugi start bez zamknięcia: ta sama wersja, inna wersja, puste parametry | `core/init`, `core/sizes` |
| Krótki pierwszy start, który tylko zadaje pytania, a po nim właściwy z innymi flagami i inną wersją | `core/init` |
| Każda granica wersji SDK, po obu stronach: rozmiary danych, warstwy, model gogli, czujniki, wibracje, granica | `core/sizes`, `stats::encoded_size_and_layout_per_version`, `controls::sizes` |
| Całe działanie ze starymi i nowymi wersjami SDK | `xr::core_minor_3`, `xr::core_minor_16`, `xr::core_minor_20`, `xr::core_minor_24`, `xr::core_minor_37`, `xr::core_minor_64`, `xr::picture_minor_24` |
| Start bez podłączonych gogli | `xr::no_headset` |
| Utworzenie drugiej sesji przy żywej pierwszej, także z innego wątku | `core/errors` |
| Ostatni błąd: osobny dla wątku, zostaje po udanym wywołaniu, znany także przed startem i po nieudanym starcie | `core/errors`, `core/init`, `guard::errors_of_a_whole_run` |
| Puste wskaźniki i zła sesja dają kod błędu, a nie awarię | `core/errors`, `core/buffer access`, `core/layers`, `core/origin`, `core/boundary`, `core/controllers`, `core/vibration`, `core/stencil` |
| Funkcje bez obsługi dają kod błędu i tekst | `core/errors`, `core/small answers` |
| Rozszerzenia LibOVR: pytanie i włączenie | `core/errors` |
| Funkcja dziennika: jeden osobny wątek, poziomy, dane gry, błąd nieudanego startu, żadnego wywołania po zamknięciu | `core/log callback`, `log::callback_of_the_game` |
| Funkcja dziennika, która sama woła LibOVR, nie blokuje zamknięcia | `core/log callback` |
| Własne wiersze gry w dzienniku: długość, poziomy, brak tekstu | `core/errors`, `core/log callback` |
| Wiele startów i zamknięć w jednym procesie | `core/init`, `core/sizes`, `core/log callback` |
| Zamknięcie z żywymi teksturami i sesją | `core/destroy` |

## Zegar i przewidywanie

| Zachowanie | Testy |
|---|---|
| Zegar biblioteki idzie dalej, gdy gra nie wysyła klatek | `core/time` |
| Zegar nie przeskakuje po utracie sesji ani po zmianie odświeżania | `xr::display_lost` |
| Krótkie uśpienie wątku trwa krótko od pierwszej tekstury | `core/time` |
| Przewidywany czas klatki rośnie równo, także dla numerów przeszłych i dalekich | `core/time`, `frame::predicted_time_is_linear`, `frame::predicted_time_uses_32_bit_indices` |
| Przewidywany czas przed pierwszą klatką | `frame::predicted_before_the_first_begin_is_now`, `xr::display_lost` |
| Przewidywany czas dla numeru, który się nie zmienia | `xr::stale_index` |
| Pytanie o pozycję w przeszłości i daleko w przyszłości | `core/time`, `tracking::time_is_kept_between_now_and_a_quarter_second`, człowiek |

## Stan sesji

| Zachowanie | Testy |
|---|---|
| Gra jest widoczna od razu po utworzeniu sesji i przez cały start | `core/status`, `xr::visible_gated_default`, `lifecycle::normal_start_is_visible_all_the_time` |
| Pytanie o stan nie czeka na klatkę i nie zabiera zdarzeń innym wątkom | `core/status` |
| Zdjęcie i założenie gogli | `xr::taken_off`, `lifecycle::status_table`, człowiek |
| Gra, która czeka na założenie gogli, startuje także po uśpieniu | `xr::mounted_gated`, `lifecycle::mounted_through_a_restart` |
| Otwarcie menu systemu: gra widoczna, ale bez sterowania | `xr::taken_off`, `xr::poses_and_picture`, człowiek |
| Gra ukryta i pokazana z powrotem | `xr::visible_gated_hidden`, `xr::taken_off` |
| Uśpienie gogli i powrót obrazu, gdy gra czeka na widoczność | `xr::visible_gated_interrupted`, człowiek |
| Uśpienie gogli, gdy gra wysyła klatki bez przerwy | `xr::always_sending_interrupted` |
| Prośba o zamknięcie gry, także gdy zaraz po niej przepada sesja | `xr::visible_gated_default`, `lifecycle::exit_request_stays` |

## Utrata gogli i środowiska OpenXR

| Zachowanie | Testy |
|---|---|
| Odłączenie gogli: kody wszystkich wywołań i stan sesji | `xr::display_lost`, `graphics::d3d12_display_lost`, `graphics::opengl_display_lost`, `graphics::vulkan_display_lost` |
| Utrata, gdy gogle są zdjęte, i ich powrót, zanim ktoś je założy | `xr::display_lost`, `lifecycle::lost_while_taken_off` |
| Zablokowane wywołanie klatki samo zauważa utratę | `xr::display_lost` |
| Gra, która wysyła klatki tylko wtedy, gdy ją widać, dowiaduje się o utracie | `xr::display_lost`, `lifecycle::visible_after_a_loss` |
| Nowa sesja po powrocie gogli, z teksturami usuniętymi i z żywymi | `xr::display_lost`, `graphics::d3d12_display_lost`, `graphics::opengl_display_lost`, `graphics::vulkan_display_lost` |
| Sesja przepada bez zapowiedzi | `xr::session_lost` |
| Środowisko OpenXR znika: gra musi zamknąć bibliotekę i uruchomić ją od nowa | `xr::runtime_gone`, `xr::lost_session_and_lost_instance`, człowiek |
| Środowisko OpenXR zapowiada, że zniknie | `xr::runtime_going` |
| Zamknięcie biblioteki po utracie, z żywą sesją i teksturami | `xr::session_lost`, `xr::runtime_going`, `graphics::d3d12_runtime_gone`, `graphics::opengl_runtime_gone`, `graphics::vulkan_runtime_gone` |
| Kolejne próby startu, gdy środowiska nie ma, i start po jego powrocie | `xr::runtime_gone`, `xr::runtime_going` |

## Klatki i statystyki

| Zachowanie | Testy |
|---|---|
| Kolejność wywołań klatki i kody za złą kolejność | `core/frames`, `frame::double_begin_and_wrong_end_change_nothing` |
| Wywołania klatki z dwóch wątków, z klatkami na zakładkę | `core/frames`, `frame::next_frame_can_be_waited_while_one_is_begun` |
| Wywołania klatki przed utworzeniem pierwszej tekstury | `core/frames`, `core/second device` |
| Stary sposób wysyłania klatek jednym wywołaniem, w obu wersjach | `core/frames`, `frame::submit_path_ends_the_frame_it_began` |
| Numer klatki równy 0, stojący w miejscu, cofnięty albo przeskakujący | `xr::stale_index`, `frame::index_zero_means_next`, `frame::index_may_go_back_repeat_and_jump` |
| Gra trzyma rytm odświeżania, także z zatrzymaną sesją | `xr::always_sending_interrupted`, człowiek |
| Usunięcie sesji, gdy inny wątek czeka na klatkę | `core/frames` |
| Statystyki: kolejność, opróżnianie, najwyżej pięć wpisów, pominięte klatki, zerowanie | `core/statistics`, `stats::newest_first_and_drained`, `stats::at_most_five_and_the_dropped_flag`, `stats::gaps_count_as_dropped`, `stats::reset_moves_the_base_and_keeps_entries` |
| Statystyki czytane po każdej klatce, gdy numer klatki stoi w miejscu | `xr::stale_index`, `stats::backward_game_index_does_not_touch_the_counters` |

## Gogle i oczy

| Zachowanie | Testy |
|---|---|
| Opis gogli: nazwa, model, rozdzielczość, odświeżanie, karta graficzna | `core/headset`, `xr::core_minor_3` |
| Opis gogli, gdy gra pyta bez podania sesji: przed pierwszą sesją, w trakcie sesji i bez gogli | `core/headset`, `xr::no_headset`, `xr::display_lost` |
| Pole widzenia każdego oka, także różnych i obróconych oczu | `xr::uneven_eyes`, `optics::mirrored_contains_both_uneven_eyes`, `optics::default_fov_of_canted_eyes` |
| Pozycja i obrót oczu; stare SDK nie dostają obrotu | `xr::uneven_eyes`, `xr::poses_and_picture`, `core/headset` |
| Zalecany rozmiar tekstur i gęstość pikseli | `core/render description`, `optics::texture_size_follows_the_scale_and_rounds_up`, `optics::pixel_density_takes_the_sharper_eye` |
| Opis rysowania dla złego numeru oka i złej sesji | `core/render description` |
| Zmiana rozstawu oczu podczas gry | `xr::changed_headset`, człowiek |
| Zmiana pola widzenia podczas gry nie zmienia pola, które gra już dostała | `xr::changed_headset` |
| Inne odświeżanie i inna rozdzielczość w następnej sesji | `xr::display_lost` |

## Ruch i pokój

| Zachowanie | Testy |
|---|---|
| Pozycja głowy i dłoni zgadza się z goglami, a obraz trafia tam, gdzie patrzy gracz | `xr::poses_and_picture`, człowiek |
| Prędkości i ich osie | `xr::poses_and_picture`, `tracking::angular_velocity_is_along_the_axes_of_the_device`, `tracking::linear_velocity_stays_along_the_axes_of_the_origin` |
| Prędkości i przyspieszenia są zwykłymi liczbami od pierwszego pytania | `core/device poses` |
| Pozycje z wywołania, które podaje też dane czujników, są takie jak ze zwykłego | `core/device poses` |
| Głowa po utracie śledzenia | `tracking::lost_head_keeps_its_last_pose` |
| Dłoń z obrotem, ale bez położenia; dłoń, która znika i wraca | `tracking::hand_keeps_its_position_while_the_orientation_goes_on`, `tracking::hand_goes_away_and_comes_back`, `xr::controls` |
| Zatrzymana pozycja dłoni po wycentrowaniu widoku | `tracking::held_poses_move_with_the_origin` |
| Pytanie o wiele urządzeń naraz, także o nieznane i nieobecne | `core/device poses`, `tracking::device_list_results` |
| Środek pokoju na wysokości oczu i na podłodze | `core/origin`, `core/trackers`, `xr::core_minor_16` |
| Środowisko OpenXR, które nie zna podłogi | `xr::no_floor` |
| Centrowanie przez grę, także z przechyloną głową i patrząc pionowo | `core/origin`, `origin::a_steep_look_has_no_yaw`, `origin::roll_disappears` |
| Centrowanie w menu systemu | `xr::recenter`, człowiek |
| Pierwsza tekstura nie przesuwa wybranego wcześniej środka pokoju | `core/origin` |
| Miejsce w pokoju zostaje po uśpieniu i powrocie sesji | `xr::taken_off` |
| Trzy czujniki stoją w miejscu w pokoju, także po wycentrowaniu i w obu środkach pokoju | `core/trackers`, `tracking::trackers_stand_still_in_the_room` |
| Ustawienia śledzenia ze starych SDK | `core/trackers` |

## Granica pokoju

| Zachowanie | Testy |
|---|---|
| Punkty granicy, ich kolejność i wymiary, także po przesunięciu środka pokoju | `core/boundary`, `boundary::corners_go_clockwise_from_far_left`, `boundary::dimensions_do_not_turn` |
| Odległość punktu, głowy i dłoni od granicy | `core/boundary`, `boundary::distance_is_positive_inside_and_negative_outside`, `boundary::a_quarter_of_a_metre_triggers` |
| Brak granicy | `xr::core_minor_3`, `xr::no_floor` |
| Prośba o pokazanie granicy i jej wygląd | `core/boundary` |
| Granica leży tam, gdzie prawdziwy obszar gry | człowiek |

## Kontrolery

| Zachowanie | Testy |
|---|---|
| Każdy przycisk, dotyk, spust i gałka obu dłoni | `xr::controls`, `controls::every_hand_input_alone`, człowiek |
| Martwe strefy gałek i spustów | `xr::controls`, `controls::stick_dead_zone`, `controls::trigger_dead_zone` |
| Wskazywanie palcem i kciuk w górę | `xr::controls`, `controls::hands_without_data_make_no_gestures` |
| Pytanie o jedną dłoń, obie, pada, pilota i nieznany rodzaj | `core/controllers`, `controls::types` |
| Aktywny kontroler zmienia się z tym, czego używa gracz | `xr::controls`, `controls::touch_makes_a_hand_active`, `controls::missing_pad_gives_way_to_the_active_hands` |
| Kontroler wyłączony i kontroler poza zasięgiem wzroku | `xr::controls` |
| Kontrolery bez sterowania: gra dostaje zera, a oba są podłączone | `xr::controls`, `xr::poses_and_picture`, `controls::without_focus` |
| Dłoń leży tam, gdzie w oryginale względem kontrolera | `xr::poses_and_picture`, człowiek |
| Pad Xbox: przyciski, gałki, spusty, podłączanie | `controls::every_pad_button`, `controls::pad_axes`, `pad::empty_slots_are_asked_one_by_one`, `pad::only_the_slot_of_the_pad_is_asked`, człowiek |

## Wibracje

| Zachowanie | Testy |
|---|---|
| Stała wibracja: jeden impuls, powtarzanie, zatrzymanie, limit czasu | `xr::vibration`, `haptics::one_set_is_one_pulse`, `haptics::same_value_is_sent_once_per_second`, człowiek |
| Wibracja z próbek: kolejka, brak miejsca, koniec, bardzo krótki impuls | `core/vibration`, `xr::vibration`, `haptics::queue_has_room_for_492_samples`, `haptics::short_tick_is_not_lost` |
| Stała wartość opróżnia kolejkę próbek | `core/vibration`, `haptics::constant_empties_the_queue` |
| Wibracje bez sterowania i bez kontrolera | `core/vibration` |
| Wibracje pada Xbox i ich limit czasu | `haptics::motor_speeds`, `haptics::pad_pulse_ends_once`, człowiek |

## Dźwięk

| Zachowanie | Testy |
|---|---|
| Głośniki i mikrofon we wszystkich postaciach, które zna LibOVR, także ich brak | `core/audio`, `audio::a_whole_device_or_none`, `audio::the_first_name_that_fits`, `audio::a_name_that_windows_cut`, człowiek |
| Wczytanie pliku WAV, także uszkodzonego i nieznanego | `core/helpers`, `wav::every_format`, `wav::bad_headers`, `wav::short_and_cut_files` |
| Wibracje zrobione z dźwięku i zwalnianie obu | `core/helpers`, `wav::haptics_take_320_samples_per_second` |

## Właściwości i drobne odpowiedzi

| Zachowanie | Testy |
|---|---|
| Wartości początkowe wszystkich znanych właściwości | `core/properties`, `properties::start_values` |
| Zapis i odczyt, zły rodzaj, nieznana nazwa, wartości tylko do odczytu | `core/properties`, `properties::wrong_names_and_kinds`, `properties::read_only` |
| Przestrzeń kolorów i zewnętrzne kamery | `core/small answers`, `stubs::colors`, `stubs::camera_names` |
| Kasowanie prośby o wycentrowanie widoku | `core/small answers` |
| Wywołania, którymi gra podaje nazwę swojego silnika, kompilator i dane o sobie | `core/small answers` |
| Macierze rzutowania, zmiana skrętności osi i pozycje oczu z funkcji pomocniczych | `core/helpers`, `helpers::projection_of_a_square_view`, `helpers::flip_mirrors_x`, `helpers::eyes_turn_with_the_head` |

## Tekstury

| Zachowanie | Testy |
|---|---|
| Wszystkie formaty koloru i ich jasność na ekranie | `picture/textures`, `textures::colour_formats`, człowiek |
| Formaty głębi i widoki, które gra na nich tworzy | `core/textures`, `picture/depth`, `textures::depth_formats` |
| Widok do zapisu bez podanego opisu (Direct3D 11) | `core/textures` |
| Formaty skompresowane | `picture/textures`, `textures::compressed_formats` |
| Wiele próbek na piksel | `picture/textures`, `picture/depth`, `compose::depth_with_samples_is_read_from_the_middle_one` |
| Mniejsze poziomy tekstury, także tworzone przez bibliotekę | `picture/textures`, `picture/cube`, `textures::mips` |
| Tablice i tekstury sześcienne | `picture/textures`, `picture/cube`, `textures::cubes` |
| Odrzucone opisy tekstur i ich kody | `core/textures`, `textures::invalid_descriptions`, `textures::first_fault_wins`, `textures::protected_content` |
| Kolejność tekstur, zatwierdzanie bez klatki i dwa zatwierdzenia w jednej klatce | `core/textures`, `core/buffer access`, `picture/textures`, `textures::ring_order` |
| Tekstura statyczna | `core/textures`, `picture/textures`, `textures::static_image_is_full_once_shown` |
| Użycie tekstury już usuniętej | `core/buffer access`, `core/destroy` |
| Drugie urządzenie graficzne albo inna biblioteka graficzna w jednej sesji | `core/second device`, `core/another API` |
| Tworzenie i usuwanie tekstur na różnych wątkach | `core/second device`, `core/OpenGL threads` |
| Usunięte, odrzucone i pokazane tekstury niczego po sobie nie zostawiają (Direct3D 11, Direct3D 12 i OpenGL) | `core/textures`, `core/Direct3D 12 references`, `core/OpenGL names` |

## Direct3D 12, OpenGL i Vulkan

| Zachowanie | Testy |
|---|---|
| Direct3D 12: zła kolejka, inna karta, interfejsy i flagi tekstur | `core/Direct3D 12 devices`, `core/Direct3D 12 on another adapter`, `core/Direct3D 12 interfaces`, `core/Direct3D 12 textures`, `d3d12::queues_that_do_not_fit` |
| Direct3D 12: tekstura usunięta zaraz po rysowaniu | `core/Direct3D 12 quick ends` |
| OpenGL: opisy, cele i flagi tekstur | `core/OpenGL descriptions`, `core/OpenGL without bind flags`, `graphics::gl_refusals`, `graphics::gl_targets` |
| OpenGL: wywołania bez kontekstu | `core/OpenGL without a context` |
| OpenGL: stan gry po naszych wywołaniach jest taki jak przed nimi | `core/OpenGL state` |
| Vulkan: listy rozszerzeń i pytanie o ich długość | `core/vulkan: extensions`, `graphics::extension_lists`, `vulkan::list_of_extensions` |
| Vulkan: wybór karty i zła kolejność przygotowań | `core/vulkan: physical device`, `core/vulkan: NULL` |
| Vulkan: brak kolejki i zmiana kolejki podczas gry | `core/vulkan: no queue`, `core/vulkan: another queue` |
| Vulkan: gra usuwa swoje urządzenie przed końcem sesji albo zmienia je na inne | `core/vulkan: device gone before the session`, `core/vulkan: queue of the next device` |
| Vulkan: formaty, których karta nie ma | `core/vulkan: BGRX`, `graphics::vulkan_picture` |
| Cały zestaw pytań `core` w tych bibliotekach | `graphics::d3d12_core`, `graphics::opengl_core`, `graphics::vulkan_core` |
| Obraz w tych bibliotekach jest taki jak w Direct3D 11 | `graphics::d3d12_picture`, `graphics::opengl_picture`, `graphics::vulkan_picture`, `graphics::d3d12_room`, `graphics::opengl_room`, `graphics::vulkan_room`, człowiek |
| Sterownik, który nie udostępnia tekstur | `graphics::opengl_picture_through_memory`, `graphics::vulkan_picture_without_extensions` |

## Warstwy obrazu

| Zachowanie | Testy |
|---|---|
| Obraz oczu: jedna albo dwie tekstury, wycinki, obrót głowy między rysowaniem i pokazaniem | `picture/eye`, `compose::viewports` |
| Panel: miejsce, rozmiar, widok z tyłu, wielkość ujemna i zerowa | `picture/quad`, `compose::quad_places` |
| Walec, także z boku, z zewnątrz i ze złymi wymiarami | `picture/cylinder`, `core/layers`, `compose::cylinder_places` |
| Sześcian z otoczeniem | `picture/cube`, `compose::cube_axes` |
| Warstwa z własną macierzą, warstwa o zmiennej gęstości i warstwa bezpośrednia | `picture/matrix`, `compose::octilinear_places`, `compose::direct_fills_the_view` |
| Kolejność warstw, puste miejsca na liście i nadmiar warstw | `picture/order`, `core/layers`, `layers::empty_and_refused_types` |
| Przezroczystość | `picture/order`, `compose::premultiplied_blending` |
| Zasłanianie według głębi, także z odwróconą głębią i skalą świata | `picture/depth`, `compose::layers_hide_each_other_by_distance`, `compose::world_scale_multiplies_the_distance_of_a_scene` |
| Początek obrazu w lewym dolnym rogu | `picture/flags`, `compose::bottom_left_mirrors_the_rows_of_the_whole_texture` |
| Warstwy przypięte do głowy | `picture/eye`, `picture/quad`, `compose::head_locked_frames`, człowiek |
| Rozstaw oczu podany przez grę w klatce; jego obrót się nie liczy | `picture/eye`, `picture/quad`, `compose::eye_offsets_make_the_stereo_of_a_panel` |
| Nieliczbowe i zerowe pozycje oraz obroty o złej długości | `picture/eye`, `picture/quad`, `core/layers`, `layers::a_pose_that_is_no_number_stays`, `compose::nan_in_the_shader` |
| Warstwy z błędem: kod, a potem ta sama klatka kończy się dobrze | `core/layers` |
| Wszystkie rodzaje warstw w jednej klatce, widziane z zewnątrz gry | `xr::room`, człowiek |
| Wysoka jakość pod ostrym kątem | `picture/flags`, `compose::high_quality_is_sharper_at_a_steep_angle`, człowiek |
| Stan Direct3D 11 gry po naszych wywołaniach jest taki jak przed nimi | `picture/state`, `compose::state_of_the_game` |

## Podgląd na monitorze i siatka pola widzenia

| Zachowanie | Testy |
|---|---|
| Podgląd obu oczu, jednego oka i z równymi bokami | `picture/mirror`, `compose::mirror_is_filled_and_cut_on_one_axis`, człowiek |
| Podgląd zostaje, gdy gra nie wysyła klatek | `picture/mirror` |
| Złe opisy podglądu, drugi podgląd i użycie po usunięciu | `picture/mirror errors`, `textures::mirror_formats` |
| Siatka: cztery kształty, dwa kroki pytania, inne pole widzenia, za mały bufor | `core/stencil`, `picture/stencil`, `xr::picture`, `stencil::sources` |
| Siatka dla obróconego oka i gogli bez maski | `stencil::an_upright_view_of_a_turned_eye`, `stencil::without_a_usable_mask_the_whole_view_is_visible`, `core/stencil` |

## Lista gier, uruchamianie i biblioteka SteamVR

| Zachowanie | Testy |
|---|---|
| Gry ze wszystkich bibliotek, także na innym dysku i w folderze z polskimi i chińskimi znakami | `library::finds_games_and_registers`, `games::a_library`, `games::volumes`, `system::volumes`, `system::registry` |
| Dodatki do gier, części oprogramowania Mety i programy z nieznanych źródeł nie są na liście | `library::finds_games_and_registers`, `manifest::not_a_game`, `games::a_library` |
| Dane gry w każdej postaci, w jakiej zapisuje je Meta | `manifest::a_game`, `manifest::launch_file`, `manifest::parameters_stay_as_they_are`, `games::mini_file_first` |
| Dane gry, które wskazują plik poza jej folderem albo mają złą nazwę, są odrzucane | `manifest::launch_file`, `manifest::wrong_name`, `games::refused_manifest_is_not_an_update` |
| Dysk z grami odłączony i podłączony z powrotem | `library::follows_the_disk`, `games::library_goes_away_and_comes_back` |
| Gra przeniesiona, zaktualizowana i usunięta | `library::follows_the_disk`, `games::removed_and_moved` |
| Aplikacja Mety właśnie zapisuje dane gry | `library::locked_manifest_keeps_the_game`, `games::broken_manifest`, `manifest::broken_json` |
| Otwarte okno nie blokuje aktualizacji gry | `library::locked_manifest_keeps_the_game` |
| Nazwa gry, także zmieniona przez gracza | `window::add_rename_remove`, `window::keyboard`, `games::a_library`, `system::programs`, `worker::names_of_the_player`, człowiek |
| Gra dodana i usunięta przez gracza | `window::add_rename_remove`, `games::added_games`, `files::player_data_comes_back` |
| Uszkodzony plik z nazwami i dodanymi grami nie kasuje niczego | `library::broken_player_file_changes_nothing`, `files::broken_player_data_is_kept` |
| Plik zajęty przez inny program przy zapisie | `files::an_open_file_is_busy`, `sync::a_busy_file_is_tried_again`, `files::replaces_a_file` |
| Wpisy w bibliotece SteamVR: nazwa, okładka, stały klucz, bez ścieżki i argumentów gry | `library::finds_games_and_registers`, `steamvr::entries`, `games::keys`, człowiek |
| SteamVR wyłączony, za stary albo odmawiający wpisu | `library::steamvr_answers`, `steamvr::runtime` |
| SteamVR włączony po otwarciu okna dostaje gry bez kliknięcia | `library::registers_a_starting_steamvr`, `worker::when_sync_runs`, człowiek |
| Gra z biblioteki dostaje OxiVR i swoje argumenty bez zmian | `library::library_game_gets_the_swap` |
| Gra bez LibOVR uruchamia się tak samo, a OxiVR nic w niej nie robi | `library::game_without_libovr`, człowiek |
| Jedna kopia gry, także po podwójnym kliknięciu i po zabiciu programu startowego | `library::one_running_copy`, `window::one_click_starts`, `launch::a_job_name_is_taken_until_it_is_closed`, `names::names_of_a_running_game`, `system::file_ids`, człowiek |
| Program z innego folderu, który gra zostawiła, nie blokuje następnego uruchomienia | `library::other_programs_do_not_block`, `running::only_programs_of_the_folder_count`, `names::programs_of_a_folder` |
| Nieudany start daje komunikat, wpis w dzienniku i zwalnia SteamVR | `library::failed_starts_are_shown`, `texts::problems`, człowiek |
| Gra, do której OxiVR nie może wejść, także za programem startowym | `library::failed_starts_are_shown`, `library::blocked_behind_a_starter`, `window::failed_start` |
| Lista środowisk OpenXR: nazwy, kolejność, znak domyślnego w Windows, zepsute i usunięte | `window::runtimes`, `runtimes::known_runtimes`, `runtimes::what_a_list_shows`, `texts::texts_of_the_window`, człowiek |
| Wybór środowiska: wspólny, dla jednej gry i na jeden start, także przy ponowieniu | `window::runtimes`, `window::retry_keeps_the_runtime`, `library::runtime_of_a_start` |
| Środowisko gry uruchomionej z biblioteki SteamVR i gry z uprawnieniami administratora | `library::runtime_of_a_start`, człowiek |
| Stan oprogramowania Mety | `window::meta`, `system::running`, człowiek |
| Gra startuje także bez oprogramowania Mety | `library::without_metas_library`, człowiek |
| Środowisko OpenXR, którego biblioteka ma nazwę albo miejsce LibOVR, dostaje swój plik, a gra dostaje OxiVR | `runtime::a_runtime_with_the_name_of_libovr`, `runtime::a_runtime_in_the_very_place_that_games_ask`, `swap::callers_on_the_stack` |
| Okno: półka z okładkami i znaczkami, dwa motywy, wąskie okno i jedna kopia okna | `window::shelf`, `pictures::a_picture_for_every_game`, `pictures::covers_the_whole_area`, `layout::tiles`, człowiek |
| Zamknięcie okna z otwartą listą zapisuje ostatnią zmianę | `window::closes_with_an_open_list` |
| Dziennik w oknie to końcówka dzienników z tego startu, bez własnych dzienników okna; bardzo długi nie zatrzymuje okna ani nie powiększa karty | `window::failed_start`, `window::long_log`, `files::lines_of_two_logs`, `files::lines_from_before_the_start_come_first`, `files::only_the_end_of_a_log_is_read`, `files::logs_of_single_processes` |
| Obsługa okna z klawiatury i nazwy dla czytnika ekranu | `window::keyboard`, `texts::texts_of_the_window` |
| Kroki startu gry aż do obrazu w goglach | `window::steps_of_a_game_that_loads_libovr`, `runtime::steps_to_the_picture`, `start::nothing_is_drawn_ahead`, `swap::stages_are_told_once` |
| Kroki i koniec gry, którą uruchomił ktoś inny albo której program startowy zniknął | `window::steps_without_the_launcher`, `worker::a_game_from_look_to_look` |
| Nieudany start w oknie: krok, przyczyna, dziennik, kopiowanie i ponowienie, bez osobnego komunikatu | `window::failed_start`, `window::game_that_ends_at_once`, `start::a_launcher_that_started_nothing` |
| Pasek między krokami zapełnia się na oczach gracza, także gdy gra pada od razu | `window::a_line_fills_from_the_left` |
| Zabicie gry: jedno kliknięcie bez okna gry, dwa z oknem; inne programy działają dalej, a następny start jest bezpieczny | `window::kill`, `window::kill_ends_one_run_only` |
| Windows nie pozwala zakończyć gry | `window::kill_that_windows_refuses` |
| Pytanie o gogle: kiedy pada, co znaczy odpowiedź i kiedy trafia do dziennika | `runtime::headset`, `window::headset_question_that_fails`, `worker::when_we_ask_for_the_headset`, `worker::answers_about_the_headset`, `runtimes::folder_of_a_client` |
| Stare dzienniki znikają, a pięćdziesiąt najnowszych zostaje | `window::old_logs`, `files::old_logs_go` |
| Teksty po polsku i angielsku według języka Windows | `texts::languages`, `texts::texts_of_the_window`, `texts::problems` |

## Instalator i przejście z Revive

| Zachowanie | Testy |
|---|---|
| Instalacja jednym kliknięciem w domyślnym folderze: pliki, menu Start, wpis w zainstalowanych aplikacjach i otwarte okno | `install::one_click_installs`, człowiek |
| Wybrany folder, także z polskimi i obcymi znakami: OxiVR dostaje w nim własny folder, działa z niego, tam się aktualizuje i znika bez śladu | `install::a_chosen_folder_stays`, człowiek |
| Folder, w którym nie można zapisywać, jest odrzucany przed pierwszą zmianą, także w cichej instalacji | `install::a_folder_without_write_access_is_refused` |
| Strony i komunikaty instalatora i dezinstalatora po polsku, w jasnym i ciemnym motywie, także przy ponownej instalacji i przy starszej wersji | `install::every_page_and_box` |
| Aktualizacja pokazuje obie wersje, wymienia wszystkie pliki, zostawia dane gracza i mówi językiem Windows | `install::an_update_replaces_all` |
| Aktualizacja nie rusza żadnego pliku, dopóki działa okno albo gra | `install::an_update_waits`, człowiek |
| Po odinstalowaniu pliki, rejestr i SteamVR są takie jak przed instalacją | `install::uninstall_leaves_nothing`, `steamvr::states_of_our_entries`, człowiek |
| Odinstalowanie, gdy SteamVR jest wyłączony albo nie odpowiada | `install::uninstall_without_steamvr`, `sync::stuck_work_is_left_alone`, `sync::an_error_does_not_stop_the_rest`, człowiek |
| Dane gracza znikają tylko wtedy, gdy wybierze „Usuń”. Domyślnie zostają | `install::uninstall_asks_for_the_data` |
| „Anuluj” w pytaniu o dane przerywa odinstalowanie i niczego nie zmienia | `install::cancelling_the_question_changes_nothing` |
| Odinstalowanie czeka na zamknięcie gry, także włączonej w trakcie pytań | `install::uninstall_waits` |
| Cicha instalacja i ciche odinstalowanie nie pokazują żadnego komunikatu | `install::an_update_waits`, `install::uninstall_asks_for_the_data`, `install::uninstall_waits` |
| Porównanie plików i rejestru, na którym stoją te testy, widzi każdą różnicę | `state::every_difference_is_named`, `state::registry_text_is_read` |
| Przejście z Revived: gry z nazwami, wpisy `hook.cmd`, pozycje w SteamVR, a na końcu propozycja odinstalowania | `takeover::moves_from_revived`, `moving::states_of_the_parts`, człowiek |
| Zamknięcie strony przejścia niczego nie zmienia, także przy uszkodzonym pliku gracza, a strona sama otwiera się tylko raz | `takeover::closing_the_page_changes_nothing`, `files::player_data_comes_back` |
| Odmowa uprawnień zostawia wszystko bez zmian, a ponowienie kończy przejście | `takeover::refused_rights_change_nothing` |
| SteamVR nie odpowiada albo nie usuwa pozycji, a po ponowieniu każda gra jest na liście raz | `takeover::steamvr_does_not_answer` |
| Pozycja usunięta ze SteamVR nie jest proponowana drugi raz, chyba że Revive doda ją od nowa | `worker::a_forgotten_manifest_can_come_back` |
| Starszy układ plików Revive | `takeover::the_old_layout_of_revive` |
| Same wpisy `hook.cmd`, bez programu | `takeover::hooks_without_an_old_program`, `revive::what_can_be_moved` |
| Bez Revive nie ma strony ani wiersza na pasku tytułu, a cudze wpisy i skróty zostają | `takeover::nothing_without_revive` |
| Co jest śladem Revive, a co nim nie jest | `revive::injectors`, `revive::hooks`, `revive::games_of_links`, `revive::manifests`, `revive::uninstallers`, `steamvr::listed_manifests`, `old::looking_works`, `old::links`, `old::manifests_need_the_injector_beside_them`, `old::uninstallers_lie_in_the_folder` |
| Polecenie, które usuwa wpisy `hook.cmd`, obejmuje tylko wpisy, które da się bezpiecznie nazwać | `revive::command_that_removes_hooks`, `revive::only_removable_names_get_into_the_command`, `revive::a_long_command_is_cut_between_entries` |

## Czego nie sprawdza żaden test

- Utrata sesji dokładnie w chwili tworzenia pierwszej tekstury. Udawane gogle nie potrafią jej wywołać.
- Ślady po usuniętych teksturach w Vulkanie.
- Odmowa instalatora na Windows starszym niż 11.
- Ostrzeżenie SmartScreen przed niepodpisanym instalatorem.
- Instalator przy wysokim kontraście.
- Wybór prawdziwego folderu Program Files. Test bierze zwykły folder z odebranym prawem zapisu.
- Odmowa instalatora i dezinstalatora uruchomionych jako administrator. Testy nie przechodzą przez pytanie Windows o uprawnienia.
- Ostrzeżenie Inno Setup, że na dysku jest za mało miejsca.
- Prawdziwe pytanie Windows o uprawnienia administratora. W GitHub Actions jest wyłączone.
- Przejście z Revive w oknie uruchomionym jako administrator.
