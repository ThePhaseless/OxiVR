# Behaviour of OxiVR and its tests

This list has the kinds of behaviour that a game sees through LibOVR and the tests that check them. The last two tables do the same for the game list, starting games and the SteamVR library, and for the installer and the move from Revive. [libovr-behaviour.md](libovr-behaviour.md) describes what exactly Meta's library does, and [differences.md](differences.md) how OxiVR differs from it. [game-libraries.md](game-libraries.md) says how OxiVR knows the player's games.

How to read the column "Tests":

- `core/…` and `picture/…` are test groups of the test game. GitHub Actions runs them on a simulated headset in all four graphics APIs. Groups with the name of an API run only in that one.
- `swap::…`, `library::…`, `window::…`, `takeover::…`, `install::…`, `xr::…`, `runtime::…` and `graphics::…` are end-to-end tests from `crates/oxivr-testgame/tests/e2e`. The tests `library::…` and `window::…` use made-up game libraries and a made-up SteamVR. The tests `window::…` and `runtime::…` use the window as a player does, and `runtime::…` starts games from it on a simulated headset. The tests `takeover::…` check the move from a made-up Revive in the window. The tests `install::…` run the real installer and uninstaller.
- The other names are tests of single rules. The first part of the name is the file.
- "person" means that only someone with a headset or a real graphics card can judge the rest. The steps are in the [headset trial](trials.md#headset-trial), and for the last two tables in the [game list trial](trials.md#game-list-trial) and the [installer trial](trials.md#installer-trial).

The test `every_behaviour_names_its_tests` makes sure that every name in the list exists and that no row is empty.

## Loading the library

| Behaviour | Tests |
|---|---|
| The game gets OxiVR instead of Meta's file, and the file itself stays unchanged | `swap::swap_works`, `swap::without_launcher_fails` |
| The swap works for every way of loading the library and leaves other libraries alone | `swap::swap_works`, `names::libovr_names`, `names::other_names` |
| A game started by another program gets OxiVR too | `swap::follows_children` |
| Paths with Polish and foreign characters, spaces and quotation marks in arguments | `swap::unicode_path_and_quotes`, `xr::core_minor_64` |
| Headset detection built into the game | `swap::swap_works`, `swap::games_see_a_headset`, `names::event_names` |
| The library has all functions of the original, and their data has the same sizes | `swap::swap_works`, `abi::every_function_type_names_an_export`, `abi::basic_layouts`, `abi::headset_and_tracking_layouts`, `abi::frame_layouts`, `abi::mirror_and_stencil_layouts`, `abi::haptics_boundary_and_audio_layouts` |
| The library works without installed Visual C++ components | `swap::no_vc_runtime_needed` |

## Start, versions, errors and log

| Behaviour | Tests |
|---|---|
| Start with valid, wrong and empty parameters | `core/init` |
| Second start without a shutdown: same version, another version, empty parameters | `core/init`, `core/sizes` |
| A short first start that only asks questions, and then the real one with other flags and another version | `core/init` |
| Every SDK version threshold, on both sides: data sizes, layers, headset model, sensors, vibration, boundary | `core/sizes`, `stats::encoded_size_and_layout_per_version`, `controls::sizes` |
| Complete runs with old and new SDK versions | `xr::core_minor_3`, `xr::core_minor_16`, `xr::core_minor_20`, `xr::core_minor_24`, `xr::core_minor_37`, `xr::core_minor_64`, `xr::picture_minor_24` |
| Start without a connected headset | `xr::no_headset` |
| Creating a second session while the first is alive, also from another thread | `core/errors` |
| Last error: separate for each thread, stays after a successful call, also known before the start and after a failed start | `core/errors`, `core/init`, `guard::errors_of_a_whole_run` |
| Null pointers and a wrong session give an error code, not a crash | `core/errors`, `core/buffer access`, `core/layers`, `core/origin`, `core/boundary`, `core/controllers`, `core/vibration`, `core/stencil` |
| Functions without support give an error code and a text | `core/errors`, `core/small answers` |
| LibOVR extensions: asking and enabling | `core/errors` |
| Log function: one separate thread, levels, the game's data, the error of a failed start, no call after shutdown | `core/log callback`, `log::callback_of_the_game` |
| A log function that itself calls LibOVR does not block the shutdown | `core/log callback` |
| The game's own lines in the log: length, levels, missing text | `core/errors`, `core/log callback` |
| Many starts and shutdowns in one process | `core/init`, `core/sizes`, `core/log callback` |
| Shutdown with live textures and a live session | `core/destroy` |

## Clock and prediction

| Behaviour | Tests |
|---|---|
| The clock of the library goes on when the game sends no frames | `core/time` |
| The clock does not jump after a lost session or a change of the refresh rate | `xr::display_lost` |
| A short sleep of a thread is short from the first texture on | `core/time` |
| The predicted time of a frame grows evenly, also for past and distant indices | `core/time`, `frame::predicted_time_is_linear`, `frame::predicted_time_uses_32_bit_indices` |
| Predicted time before the first frame | `frame::predicted_before_the_first_begin_is_now`, `xr::display_lost` |
| Predicted time for an index that does not change | `xr::stale_index` |
| Asking for a pose in the past and far in the future | `core/time`, `tracking::time_is_kept_between_now_and_a_quarter_second`, person |

## Session status

| Behaviour | Tests |
|---|---|
| The game is visible right after the session is created and during the whole start | `core/status`, `xr::visible_gated_default`, `lifecycle::normal_start_is_visible_all_the_time` |
| Asking for the status does not wait for a frame and takes no events from other threads | `core/status` |
| Taking the headset off and putting it on | `xr::taken_off`, `lifecycle::status_table`, person |
| A game that waits for the headset to be worn also starts after a sleep | `xr::mounted_gated`, `lifecycle::mounted_through_a_restart` |
| Opening the system menu: the game is visible but without input | `xr::taken_off`, `xr::poses_and_picture`, person |
| Game hidden and shown again | `xr::visible_gated_hidden`, `xr::taken_off` |
| Headset sleep and the return of the picture when the game waits to be visible | `xr::visible_gated_interrupted`, person |
| Headset sleep while the game sends frames all the time | `xr::always_sending_interrupted` |
| Request to close the game, also when the session is lost right after it | `xr::visible_gated_default`, `lifecycle::exit_request_stays` |

## Loss of the headset and of the OpenXR runtime

| Behaviour | Tests |
|---|---|
| Unplugged headset: codes of all calls and the session status | `xr::display_lost`, `graphics::d3d12_display_lost`, `graphics::opengl_display_lost`, `graphics::vulkan_display_lost` |
| Loss while the headset is not worn, and its return before anyone puts it on | `xr::display_lost`, `lifecycle::lost_while_taken_off` |
| A blocked frame call notices the loss by itself | `xr::display_lost` |
| A game that sends frames only while it is visible learns of the loss | `xr::display_lost`, `lifecycle::visible_after_a_loss` |
| New session after the headset returns, with destroyed and with live textures | `xr::display_lost`, `graphics::d3d12_display_lost`, `graphics::opengl_display_lost`, `graphics::vulkan_display_lost` |
| The session is lost without notice | `xr::session_lost` |
| The OpenXR runtime disappears: the game has to shut the library down and start it again | `xr::runtime_gone`, `xr::lost_session_and_lost_instance`, person |
| The OpenXR runtime announces that it will disappear | `xr::runtime_going` |
| Shutdown of the library after a loss, with a live session and textures | `xr::session_lost`, `xr::runtime_going`, `graphics::d3d12_runtime_gone`, `graphics::opengl_runtime_gone`, `graphics::vulkan_runtime_gone` |
| Repeated attempts to start while the runtime is gone, and the start after its return | `xr::runtime_gone`, `xr::runtime_going` |

## Frames and statistics

| Behaviour | Tests |
|---|---|
| Order of the frame calls and the codes for a wrong order | `core/frames`, `frame::double_begin_and_wrong_end_change_nothing` |
| Frame calls from two threads, with overlapping frames | `core/frames`, `frame::next_frame_can_be_waited_while_one_is_begun` |
| Frame calls before the first texture is created | `core/frames`, `core/second device` |
| The old way of sending frames with one call, in both versions | `core/frames`, `frame::submit_path_ends_the_frame_it_began` |
| Frame index that is 0, stands still, goes back or jumps | `xr::stale_index`, `frame::index_zero_means_next`, `frame::index_may_go_back_repeat_and_jump` |
| The game keeps the refresh pace, also with a stopped session | `xr::always_sending_interrupted`, person |
| Destroying the session while another thread waits for a frame | `core/frames` |
| Statistics: order, draining, at most five entries, dropped frames, reset | `core/statistics`, `stats::newest_first_and_drained`, `stats::at_most_five_and_the_dropped_flag`, `stats::gaps_count_as_dropped`, `stats::reset_moves_the_base_and_keeps_entries` |
| Statistics read after every frame while the frame index stands still | `xr::stale_index`, `stats::backward_game_index_does_not_touch_the_counters` |

## Headset and eyes

| Behaviour | Tests |
|---|---|
| Headset description: name, model, resolution, refresh rate, graphics card | `core/headset`, `xr::core_minor_3` |
| Headset description when the game asks without a session: before the first session, during a session and without a headset | `core/headset`, `xr::no_headset`, `xr::display_lost` |
| Field of view of each eye, also for uneven and rotated eyes | `xr::uneven_eyes`, `optics::mirrored_contains_both_uneven_eyes`, `optics::default_fov_of_canted_eyes` |
| Position and rotation of the eyes; old SDKs do not get the rotation | `xr::uneven_eyes`, `xr::poses_and_picture`, `core/headset` |
| Recommended texture size and pixel density | `core/render description`, `optics::texture_size_follows_the_scale_and_rounds_up`, `optics::pixel_density_takes_the_sharper_eye` |
| Render description for a wrong eye number and a wrong session | `core/render description` |
| Change of the eye distance during the game | `xr::changed_headset`, person |
| A change of the field of view during the game does not change the field that the game already got | `xr::changed_headset` |
| Another refresh rate and another resolution in the next session | `xr::display_lost` |

## Tracking and room

| Behaviour | Tests |
|---|---|
| Head and hand poses match the headset, and the picture lands where the player looks | `xr::poses_and_picture`, person |
| Velocities and their axes | `xr::poses_and_picture`, `tracking::angular_velocity_is_along_the_axes_of_the_device`, `tracking::linear_velocity_stays_along_the_axes_of_the_origin` |
| Velocities and accelerations are ordinary numbers from the first question on | `core/device poses` |
| Poses from the call that also gives sensor data are the same as from the plain one | `core/device poses` |
| Head after tracking is lost | `tracking::lost_head_keeps_its_last_pose` |
| Hand with a rotation but no position; a hand that goes away and comes back | `tracking::hand_keeps_its_position_while_the_orientation_goes_on`, `tracking::hand_goes_away_and_comes_back`, `xr::controls` |
| Held hand pose after the view is recentered | `tracking::held_poses_move_with_the_origin` |
| Asking for many devices at once, also unknown and missing ones | `core/device poses`, `tracking::device_list_results` |
| Origin of the room at eye height and on the floor | `core/origin`, `core/trackers`, `xr::core_minor_16` |
| An OpenXR runtime that does not know the floor | `xr::no_floor` |
| Recentering by the game, also with a tilted head and while looking straight up or down | `core/origin`, `origin::a_steep_look_has_no_yaw`, `origin::roll_disappears` |
| Recentering in the system menu | `xr::recenter`, person |
| The first texture does not move an origin that was chosen earlier | `core/origin` |
| The place in the room stays after a sleep and the return of the session | `xr::taken_off` |
| Three sensors stand still in the room, also after recentering and with both origins | `core/trackers`, `tracking::trackers_stand_still_in_the_room` |
| Tracking settings from old SDKs | `core/trackers` |

## Room boundary

| Behaviour | Tests |
|---|---|
| Points of the boundary, their order and dimensions, also after the origin moved | `core/boundary`, `boundary::corners_go_clockwise_from_far_left`, `boundary::dimensions_do_not_turn` |
| Distance of a point, the head and the hands from the boundary | `core/boundary`, `boundary::distance_is_positive_inside_and_negative_outside`, `boundary::a_quarter_of_a_metre_triggers` |
| No boundary | `xr::core_minor_3`, `xr::no_floor` |
| Request to show the boundary, and its look | `core/boundary` |
| The boundary lies where the real play area is | person |

## Controllers

| Behaviour | Tests |
|---|---|
| Every button, touch, trigger and stick of both hands | `xr::controls`, `controls::every_hand_input_alone`, person |
| Dead zones of sticks and triggers | `xr::controls`, `controls::stick_dead_zone`, `controls::trigger_dead_zone` |
| Pointing and thumbs-up | `xr::controls`, `controls::hands_without_data_make_no_gestures` |
| Asking for one hand, both, the gamepad, the remote and an unknown type | `core/controllers`, `controls::types` |
| The active controller changes with what the player uses | `xr::controls`, `controls::touch_makes_a_hand_active`, `controls::missing_pad_gives_way_to_the_active_hands` |
| Controller switched off and controller out of sight | `xr::controls` |
| Controllers without input focus: the game gets zeros, and both are connected | `xr::controls`, `xr::poses_and_picture`, `controls::without_focus` |
| The hand lies where it does in the original relative to the controller | `xr::poses_and_picture`, person |
| Xbox gamepad: buttons, sticks, triggers, connecting | `controls::every_pad_button`, `controls::pad_axes`, `pad::empty_slots_are_asked_one_by_one`, `pad::only_the_slot_of_the_pad_is_asked`, person |

## Vibration

| Behaviour | Tests |
|---|---|
| Constant vibration: one pulse, repeating, stopping, time limit | `xr::vibration`, `haptics::one_set_is_one_pulse`, `haptics::same_value_is_sent_once_per_second`, person |
| Vibration from samples: queue, no room, end, very short pulse | `core/vibration`, `xr::vibration`, `haptics::queue_has_room_for_492_samples`, `haptics::short_tick_is_not_lost` |
| A constant value empties the sample queue | `core/vibration`, `haptics::constant_empties_the_queue` |
| Vibration without input focus and without a controller | `core/vibration` |
| Vibration of the Xbox gamepad and its time limit | `haptics::motor_speeds`, `haptics::pad_pulse_ends_once`, person |

## Sound

| Behaviour | Tests |
|---|---|
| Speakers and microphone in all forms that LibOVR knows, also when there are none | `core/audio`, `audio::a_whole_device_or_none`, `audio::the_first_name_that_fits`, `audio::a_name_that_windows_cut`, person |
| Reading a WAV file, also a damaged and an unknown one | `core/helpers`, `wav::every_format`, `wav::bad_headers`, `wav::short_and_cut_files` |
| Vibration made from sound, and freeing both | `core/helpers`, `wav::haptics_take_320_samples_per_second` |

## Properties and small answers

| Behaviour | Tests |
|---|---|
| Start values of all known properties | `core/properties`, `properties::start_values` |
| Writing and reading, wrong type, unknown name, read-only values | `core/properties`, `properties::wrong_names_and_kinds`, `properties::read_only` |
| Colour space and external cameras | `core/small answers`, `stubs::colors`, `stubs::camera_names` |
| Clearing the request to recenter the view | `core/small answers` |
| Calls with which the game gives the name of its engine, its compiler and data about itself | `core/small answers` |
| Projection matrices, changed handedness of the axes and eye poses from the helper functions | `core/helpers`, `helpers::projection_of_a_square_view`, `helpers::flip_mirrors_x`, `helpers::eyes_turn_with_the_head` |

## Textures

| Behaviour | Tests |
|---|---|
| All colour formats and their brightness on the screen | `picture/textures`, `textures::colour_formats`, person |
| Depth formats and the views that the game creates on them | `core/textures`, `picture/depth`, `textures::depth_formats` |
| Writable view without a description (Direct3D 11) | `core/textures` |
| Compressed formats | `picture/textures`, `textures::compressed_formats` |
| Several samples per pixel | `picture/textures`, `picture/depth`, `compose::depth_with_samples_is_read_from_the_middle_one` |
| Smaller texture levels, also generated by the library | `picture/textures`, `picture/cube`, `textures::mips` |
| Arrays and cube textures | `picture/textures`, `picture/cube`, `textures::cubes` |
| Refused texture descriptions and their codes | `core/textures`, `textures::invalid_descriptions`, `textures::first_fault_wins`, `textures::protected_content` |
| Order of textures, committing without a frame and two commits in one frame | `core/textures`, `core/buffer access`, `picture/textures`, `textures::ring_order` |
| Static texture | `core/textures`, `picture/textures`, `textures::static_image_is_full_once_shown` |
| Use of a texture that is already destroyed | `core/buffer access`, `core/destroy` |
| A second graphics device or another graphics API in one session | `core/second device`, `core/another API` |
| Creating and destroying textures on different threads | `core/second device`, `core/OpenGL threads` |
| Destroyed, refused and shown textures leave nothing behind (Direct3D 11, Direct3D 12 and OpenGL) | `core/textures`, `core/Direct3D 12 references`, `core/OpenGL names` |

## Direct3D 12, OpenGL and Vulkan

| Behaviour | Tests |
|---|---|
| Direct3D 12: wrong queue, another card, interfaces and texture flags | `core/Direct3D 12 devices`, `core/Direct3D 12 on another adapter`, `core/Direct3D 12 interfaces`, `core/Direct3D 12 textures`, `d3d12::queues_that_do_not_fit` |
| Direct3D 12: texture destroyed right after drawing | `core/Direct3D 12 quick ends` |
| OpenGL: descriptions, targets and texture flags | `core/OpenGL descriptions`, `core/OpenGL without bind flags`, `graphics::gl_refusals`, `graphics::gl_targets` |
| OpenGL: calls without a context | `core/OpenGL without a context` |
| OpenGL: after our calls the state of the game is the same as before them | `core/OpenGL state` |
| Vulkan: extension lists and asking for their length | `core/vulkan: extensions`, `graphics::extension_lists`, `vulkan::list_of_extensions` |
| Vulkan: choice of the card and wrong order of preparation | `core/vulkan: physical device`, `core/vulkan: NULL` |
| Vulkan: no queue, and a change of the queue during the game | `core/vulkan: no queue`, `core/vulkan: another queue` |
| Vulkan: the game destroys its device before the end of the session or changes it for another | `core/vulkan: device gone before the session`, `core/vulkan: queue of the next device` |
| Vulkan: formats that the card does not have | `core/vulkan: BGRX`, `graphics::vulkan_picture` |
| The whole question set `core` in these APIs | `graphics::d3d12_core`, `graphics::opengl_core`, `graphics::vulkan_core` |
| The picture in these APIs is the same as in Direct3D 11 | `graphics::d3d12_picture`, `graphics::opengl_picture`, `graphics::vulkan_picture`, `graphics::d3d12_room`, `graphics::opengl_room`, `graphics::vulkan_room`, person |
| A driver that does not share textures | `graphics::opengl_picture_through_memory`, `graphics::vulkan_picture_without_extensions` |

## Picture layers

| Behaviour | Tests |
|---|---|
| Eye picture: one or two textures, parts of them, head rotation between drawing and showing | `picture/eye`, `compose::viewports` |
| Panel: place, size, view from behind, negative and zero size | `picture/quad`, `compose::quad_places` |
| Cylinder, also from the side, from outside and with wrong dimensions | `picture/cylinder`, `core/layers`, `compose::cylinder_places` |
| Cube with the surroundings | `picture/cube`, `compose::cube_axes` |
| Layer with its own matrix, layer with varying density and direct layer | `picture/matrix`, `compose::octilinear_places`, `compose::direct_fills_the_view` |
| Order of layers, empty places in the list and too many layers | `picture/order`, `core/layers`, `layers::empty_and_refused_types` |
| Transparency | `picture/order`, `compose::premultiplied_blending` |
| Hiding by depth, also with reversed depth and world scale | `picture/depth`, `compose::layers_hide_each_other_by_distance`, `compose::world_scale_multiplies_the_distance_of_a_scene` |
| Origin of the picture at the bottom left | `picture/flags`, `compose::bottom_left_mirrors_the_rows_of_the_whole_texture` |
| Head-locked layers | `picture/eye`, `picture/quad`, `compose::head_locked_frames`, person |
| Eye distance given by the game in the frame; its rotation does not count | `picture/eye`, `picture/quad`, `compose::eye_offsets_make_the_stereo_of_a_panel` |
| Poses that are zero or not a number, and rotations of a wrong length | `picture/eye`, `picture/quad`, `core/layers`, `layers::a_pose_that_is_no_number_stays`, `compose::nan_in_the_shader` |
| Layers with an error: a code, and then the same frame ends well | `core/layers` |
| All kinds of layers in one frame, seen from outside the game | `xr::room`, person |
| High quality at a steep angle | `picture/flags`, `compose::high_quality_is_sharper_at_a_steep_angle`, person |
| After our calls the Direct3D 11 state of the game is the same as before them | `picture/state`, `compose::state_of_the_game` |

## Mirror on the monitor and field-of-view stencil

| Behaviour | Tests |
|---|---|
| Mirror of both eyes, of one eye and with equal sides | `picture/mirror`, `compose::mirror_is_filled_and_cut_on_one_axis`, person |
| The mirror stays when the game sends no frames | `picture/mirror` |
| Wrong mirror descriptions, a second mirror and use after destroying | `picture/mirror errors`, `textures::mirror_formats` |
| Stencil: four shapes, two steps of asking, another field of view, too small a buffer | `core/stencil`, `picture/stencil`, `xr::picture`, `stencil::sources` |
| Stencil for a rotated eye and for a headset without a mask | `stencil::an_upright_view_of_a_turned_eye`, `stencil::without_a_usable_mask_the_whole_view_is_visible`, `core/stencil` |

## Game list, starting and the SteamVR library

| Behaviour | Tests |
|---|---|
| Games from all libraries, also on another disk and in a folder with Polish and Chinese characters | `library::finds_games_and_registers`, `games::a_library`, `games::volumes`, `system::volumes`, `system::registry` |
| Add-ons for games, parts of Meta's software and programs from unknown sources are not on the list | `library::finds_games_and_registers`, `manifest::not_a_game`, `games::a_library` |
| Game data in every form in which Meta stores it | `manifest::a_game`, `manifest::launch_file`, `manifest::parameters_stay_as_they_are`, `games::mini_file_first` |
| Game data that points to a file outside the game's folder or has a wrong name is refused | `manifest::launch_file`, `manifest::wrong_name`, `games::refused_manifest_is_not_an_update` |
| Disk with games disconnected and connected again | `library::follows_the_disk`, `games::library_goes_away_and_comes_back` |
| Game moved, updated and removed | `library::follows_the_disk`, `games::removed_and_moved` |
| Meta's app is just writing the game data | `library::locked_manifest_keeps_the_game`, `games::broken_manifest`, `manifest::broken_json` |
| An open window does not block a game's update | `library::locked_manifest_keeps_the_game` |
| Name of a game, also when changed by the player and when the game has only the name of its engine | `games::name_of_the_engine_is_no_name_of_a_game`, `window::add_rename_remove`, `window::keyboard`, `games::a_library`, `system::programs`, `worker::names_of_the_player`, person |
| Game added and removed by the player | `window::add_rename_remove`, `games::added_games`, `files::player_data_comes_back` |
| A damaged file with names and added games deletes nothing | `library::broken_player_file_changes_nothing`, `files::broken_player_data_is_kept` |
| File in use by another program while it is being saved | `files::an_open_file_is_busy`, `sync::a_busy_file_is_tried_again`, `files::replaces_a_file` |
| Entries in the SteamVR library: name, cover, constant key, without the game's path and arguments | `library::finds_games_and_registers`, `steamvr::entries`, `games::keys`, person |
| SteamVR switched off, too old or refusing an entry | `library::steamvr_answers`, `steamvr::runtime` |
| SteamVR started after the window was opened gets the games without a click | `library::registers_a_starting_steamvr`, `worker::when_sync_runs`, person |
| A game from the library gets OxiVR and its arguments unchanged | `library::library_game_gets_the_swap` |
| A game without LibOVR starts the same way, and OxiVR does nothing in it | `library::game_without_libovr`, person |
| One copy of a game, also after a double click and after the launcher was killed | `library::one_running_copy`, `window::one_click_starts`, `launch::a_job_name_is_taken_until_it_is_closed`, `names::names_of_a_running_game`, `system::file_ids`, person |
| A program from another folder that the game left running does not block the next start | `library::other_programs_do_not_block`, `running::only_programs_of_the_folder_count`, `names::programs_of_a_folder` |
| A failed start gives a message and a log entry, and releases SteamVR | `library::failed_starts_are_shown`, `texts::problems`, person |
| A game that OxiVR cannot get into, also behind a starter program | `library::failed_starts_are_shown`, `library::blocked_behind_a_starter`, `window::failed_start` |
| List of OpenXR runtimes: names, order, mark of the Windows default, broken and removed ones | `window::runtimes`, `runtimes::known_runtimes`, `runtimes::what_a_list_shows`, `texts::texts_of_the_window`, person |
| Choice of the runtime: shared, for one game and for one start, also when retrying | `window::runtimes`, `window::retry_keeps_the_runtime`, `library::runtime_of_a_start` |
| Runtime of a game started from the SteamVR library and of a game with administrator rights | `library::runtime_of_a_start`, person |
| State of Meta's software | `window::meta`, `system::running`, person |
| A game also starts without Meta's software | `library::without_metas_library`, person |
| An OpenXR runtime whose library has the name or the place of LibOVR gets its own file, and the game gets OxiVR | `runtime::a_runtime_with_the_name_of_libovr`, `runtime::a_runtime_in_the_very_place_that_games_ask`, `swap::callers_on_the_stack` |
| Window: shelf with covers and badges, the installed version in the title bar, two themes, narrow window and one copy of the window | `window::shelf`, `pictures::a_picture_for_every_game`, `pictures::covers_the_whole_area`, `layout::tiles`, person |
| Closing the window with an open list saves the last change | `window::closes_with_an_open_list` |
| The log in the window is the end of the logs of this start, without the window's own logs; a very long one neither stops the window nor enlarges the card | `window::failed_start`, `window::long_log`, `files::lines_of_two_logs`, `files::lines_from_before_the_start_come_first`, `files::only_the_end_of_a_log_is_read`, `files::logs_of_single_processes` |
| Using the window from the keyboard, and names for a screen reader | `window::keyboard`, `texts::texts_of_the_window` |
| Steps of a game's start up to the picture in the headset | `window::steps_of_a_game_that_loads_libovr`, `runtime::steps_to_the_picture`, `start::nothing_is_drawn_ahead`, `swap::stages_are_told_once` |
| A start on SteamVR starts SteamVR when it is off, waits for the headset and then starts the game; Kill ends the wait, the player can play without the headset, and a game that somebody else starts meanwhile is not started again | `runtime::a_start_waits_for_steamvr_and_the_headset`, `start::a_start_that_waits_for_the_headset`, `runtimes::program_that_starts_a_client`, `worker::a_game_from_look_to_look`, person |
| No headset came: the game was not started, the card says why, and Retry waits again. A game that cannot start says so without a wait | `runtime::a_start_waits_for_steamvr_and_the_headset`, `start::a_launcher_that_started_nothing`, `texts::problems` |
| Windows cannot start SteamVR: the window says so and goes on waiting. SteamVR's program is missing: the game starts without a wait | `runtime::a_start_waits_for_steamvr_and_the_headset` |
| Where Steam is installed, it is Steam that starts SteamVR | `runtime::steam_starts_steamvr`, person |
| A click on a game that has just ended starts it again | `window::a_click_right_after_the_end_starts_the_game` |
| Steps and end of a game that someone else started or whose launcher is gone | `window::steps_without_the_launcher`, `worker::a_game_from_look_to_look` |
| Failed start in the window: step, reason, log, copying and retrying, without a separate message | `window::failed_start`, `window::game_that_ends_at_once`, `start::a_launcher_that_started_nothing` |
| The bar between the steps fills before the player's eyes, also when the game fails at once | `window::a_line_fills_from_the_left` |
| Killing a game: one click without a game window, two with one; other programs go on, and the next start is safe | `window::kill`, `window::kill_ends_one_run_only` |
| Windows does not allow the game to be ended | `window::kill_that_windows_refuses` |
| Question about the headset: when it is asked, what the answer means and when it goes to the log | `runtime::headset`, `window::headset_question_that_fails`, `worker::when_we_ask_for_the_headset`, `worker::answers_about_the_headset`, `runtimes::folder_of_a_client` |
| Old logs go away, and the fifty newest stay | `window::old_logs`, `files::old_logs_go` |
| Logs without the name of the user | `log::the_name_of_the_user_stays_out`, `library::debug_mode_of_a_start` |
| Debug mode: what the game and the runtime were asked and answered, also vibration | `xr::debug_mode`, `xr::vibration`, `debug::only_changes_are_written`, `debug::calls_of_a_second`, `debug::a_closure_names_its_export`, `layers::a_layer_without_its_poses`, person |
| Each unusually long call has a line with its time | `debug::unusually_long_calls`, `debug::a_call_that_hangs_for_seconds`, `log::time_of_day` |
| The debug mode does not flood its log and is silent when it is off | `debug::a_text_that_changes_in_every_frame`, `xr::debug_mode`, `xr::controls` |
| Switching the debug mode on in the window, from SteamVR, by path and by variable; an old variable of SteamVR does not count | `window::debug_mode`, `library::debug_mode_of_a_start`, `files::player_data_comes_back` |
| The card shows no lines of the debug mode, and its log goes with the normal one | `files::logs_of_single_processes`, `files::old_logs_go`, `window::old_logs` |
| Texts in Polish and English, by the language of Windows | `texts::languages`, `texts::texts_of_the_window`, `texts::problems` |

## Installer and the move from Revive

| Behaviour | Tests |
|---|---|
| Installation with one click in the default folder: files, Start menu, entry in the installed apps and an open window | `install::one_click_installs`, person |
| Chosen folder, also with Polish and foreign characters: OxiVR gets its own folder in it, runs from it, is updated there and goes away without a trace | `install::a_chosen_folder_stays`, person |
| A folder that cannot be written to is refused before the first change, also in a silent installation | `install::a_folder_without_write_access_is_refused` |
| Pages and messages of the installer and uninstaller in Polish, in the light and the dark theme, also when reinstalling and with an older version | `install::every_page_and_box` |
| An update shows both versions, replaces all files, keeps the player's data and speaks the language of Windows | `install::an_update_replaces_all` |
| An update touches no file while the window or a game is running | `install::an_update_waits`, person |
| After uninstalling, the files, the registry and SteamVR are as they were before the installation | `install::uninstall_leaves_nothing`, `steamvr::states_of_our_entries`, person |
| Uninstalling while SteamVR is off or does not answer | `install::uninstall_without_steamvr`, `sync::stuck_work_is_left_alone`, `sync::an_error_does_not_stop_the_rest`, person |
| The player's data goes away only when they choose "Delete". By default it stays | `install::uninstall_asks_for_the_data` |
| "Cancel" in the question about the data stops uninstalling and changes nothing | `install::cancelling_the_question_changes_nothing` |
| Uninstalling waits for the game to be closed, also one started during the questions | `install::uninstall_waits` |
| Silent installation and silent uninstallation show no message | `install::an_update_waits`, `install::uninstall_asks_for_the_data`, `install::uninstall_waits` |
| The comparison of files and registry on which these tests rely sees every difference | `state::every_difference_is_named`, `state::registry_text_is_read` |
| Move from Revived: games with names, `hook.cmd` entries, SteamVR entries and, at the end, the offer to uninstall | `takeover::moves_from_revived`, `moving::states_of_the_parts`, person |
| Closing the page of the move changes nothing, also with a damaged player file, and the page opens by itself only once | `takeover::closing_the_page_changes_nothing`, `files::player_data_comes_back` |
| Refused rights leave everything unchanged, and a retry finishes the move | `takeover::refused_rights_change_nothing` |
| SteamVR does not answer or does not remove the entries, and after a retry every game is on the list once | `takeover::steamvr_does_not_answer` |
| An entry removed from SteamVR is not offered a second time, unless Revive adds it again | `worker::a_forgotten_manifest_can_come_back` |
| Older layout of the Revive files | `takeover::the_old_layout_of_revive` |
| Only `hook.cmd` entries, without the program | `takeover::hooks_without_an_old_program`, `revive::what_can_be_moved` |
| Without Revive there is no page and no row in the title bar, and foreign entries and shortcuts stay | `takeover::nothing_without_revive` |
| What is a trace of Revive and what is not | `revive::injectors`, `revive::hooks`, `revive::games_of_links`, `revive::manifests`, `revive::uninstallers`, `steamvr::listed_manifests`, `old::looking_works`, `old::links`, `old::manifests_need_the_injector_beside_them`, `old::uninstallers_lie_in_the_folder` |
| The command that removes `hook.cmd` entries covers only entries that can be named safely | `revive::command_that_removes_hooks`, `revive::only_removable_names_get_into_the_command`, `revive::a_long_command_is_cut_between_entries` |

## What no test checks

- Loss of the session at the very moment when the first texture is created. The simulated headset cannot cause it.
- Leftovers of destroyed textures in Vulkan.
- The installer's refusal on a Windows older than 11.
- The SmartScreen warning about an unsigned installer.
- The installer in high contrast.
- Choosing the real Program Files folder. The test takes an ordinary folder without write access.
- The refusal of an installer and uninstaller started as administrator. The tests do not go through the Windows question about rights.
- The Inno Setup warning about too little disk space.
- The real Windows question about administrator rights. It is switched off in GitHub Actions.
- The move from Revive in a window started as administrator.
- The real SteamVR during a wait: that it refuses the question until the headset is connected, and that it stays open and quiet meanwhile. The window trial has the steps. The time limit of the wait, and that the card of a start with a connected headset never shows a wait, are checked only as a rule.
