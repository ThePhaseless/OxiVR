//! `--plain`: a game that does not use LibOVR. It is a visible window that stays until it is closed.
//! With `--reach` it also does the first steps of a game that does, `--hidden` shows no window, and
//! `--exit` ends it at once.

use oxivr_core::abi::Posef;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, MSG, PostQuitMessage,
    RegisterClassW, WINDOW_STYLE, WM_DESTROY, WNDCLASSW, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
};
use windows::core::{HSTRING, w};

use crate::libovr::{self, Eyes, Game};
use crate::options::{Options, Reach};
use crate::report::Report;

unsafe extern "system" fn window_procedure(
    window: HWND,
    message: u32,
    wide: WPARAM,
    long: LPARAM,
) -> LRESULT {
    if message == WM_DESTROY {
        unsafe { PostQuitMessage(0) };
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(window, message, wide, long) }
}

/// Returns the exit code when the window is closed, or 1 when a step of `--reach` fails.
pub fn run(options: &Options) -> Result<i32, String> {
    if let Some(code) = options.exit {
        return Ok(code);
    }
    let class = WNDCLASSW {
        lpfnWndProc: Some(window_procedure),
        lpszClassName: w!("oxivr-plain"),
        ..Default::default()
    };
    let title = HSTRING::from(format!("oxivr-plain {}", std::process::id()));
    let visible = if options.hidden {
        WINDOW_STYLE::default()
    } else {
        WS_VISIBLE
    };
    unsafe {
        RegisterClassW(&class);
        CreateWindowExW(
            Default::default(),
            class.lpszClassName,
            &title,
            WS_OVERLAPPEDWINDOW | visible,
            100,
            100,
            480,
            320,
            None,
            None,
            None,
            None,
        )
        .map_err(|e| format!("CreateWindowExW: {e}"))?;
    }
    // The session lives as long as the window.
    let _game = match options.reach.map(|step| reach(step, options)) {
        Some(Err(text)) => {
            eprintln!("oxivr-testgame: {text}");
            return Ok(1);
        }
        Some(Ok(game)) => game,
        None => None,
    };
    let mut message = MSG::default();
    unsafe {
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            DispatchMessageW(&message);
        }
    }
    Ok(0)
}

/// Does the steps of a LibOVR game up to this one. The library alone gives no [`Game`].
fn reach(step: Reach, options: &Options) -> Result<Option<Game>, String> {
    // Nobody reads this report; the errors come back as a text.
    let library = libovr::load(options, &mut Report::new(&[], options.minor))
        .map_err(|(code, text)| format!("loading LibOVR gave {code}: {text}"))?;
    if step == Reach::Library {
        return Ok(None);
    }
    let game = Game::start(library.api, options.minor)?;
    if step == Reach::Picture {
        let eyes = Eyes::new(&game)?;
        eyes.draw()?;
        let result = game.frame(&[&eyes.layer([Posef::IDENTITY; 2])])?;
        game.api.ok("ovr_EndFrame", result)?;
    }
    Ok(Some(game))
}
