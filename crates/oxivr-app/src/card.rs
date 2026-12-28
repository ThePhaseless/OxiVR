//! The open game: its cover over the whole window and the card with its buttons, the steps of its
//! start and its log.

use std::io::Write;
use std::os::windows::process::CommandExt;
use std::process::{Command as Program, Stdio};
use std::time::Duration;

use oxivr_core::abi::LOG_ERROR;
use oxivr_core::log::write_file;
use oxivr_library::files::LogLine;
use oxivr_library::layout::Layout;
use oxivr_library::start::{self, STEPS};
use oxivr_library::texts::Label;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows_reactor::*;

use crate::icons::{self, WHITE, glyph, named_glyph};
use crate::window::{BEAT, List, Message, Open, Phase, Window, flyout, with_shadow};
use crate::worker::{Row, Run};

/// How much larger the cover is while each step of a start goes on, and after an error.
const ZOOM: [f64; STEPS] = [1.14, 1.10, 1.06, 1.03];
const ZOOM_OF_AN_ERROR: f64 = 1.10;

const BLURRING: Duration = Duration::from_secs(1);
const ZOOMING: Duration = Duration::from_millis(1200);
const VEIL: Duration = Duration::from_millis(300);
/// A circle, and a line between two of them.
const CIRCLE: Duration = Duration::from_millis(300);
const LINE: Duration = Duration::from_millis(450);

/// The dark material of the card. The library has the real one only for the desktop behind the
/// window.
const CARD: Color = Color::argb(0xD1, 36, 36, 38);
/// Its border, and the lines in it.
const EDGE: Color = Color::argb(20, 255, 255, 255);

impl Window {
    /// The cover. It starts exactly over its tile and grows until it covers the window.
    pub fn cover(
        &self,
        layout: &Layout,
        open: &Open,
        row: &Row,
        context: &mut ViewContext<Self>,
    ) -> View {
        let hero = layout.hero;
        let is_large = matches!(open.phase, Phase::Growing | Phase::Filled);
        let games = self.rows();
        let index = games.iter().position(|game| game.key == row.key);
        let over_tile = layout.over(layout.tile(index.unwrap_or_default(), self.scroll));
        let (scale, x, y) = if is_large { (1.0, 0.0, 0.0) } else { over_tile };

        let run = self.drawn_run();
        // `None`: the game runs, or nothing happens.
        let step = match run {
            Run::Going { done, .. } if !open.is_settled => Some(done.min(STEPS - 1)),
            Run::Waiting => Some(0),
            _ => None,
        };
        let is_failed = matches!(run, Run::Failed { .. });
        let zoom = match step {
            _ if !is_large => 1.0,
            _ if is_failed => ZOOM_OF_AN_ERROR,
            Some(step) => ZOOM[step],
            None => 1.0,
        };

        let mut parts: Vec<KeyedView> = Vec::new();
        let picture = || {
            Image::new()
                .stretch(Stretch::UniformToFill)
                .horizontal_alignment(HorizontalAlignment::Center)
                .vertical_alignment(VerticalAlignment::Center)
        };
        if let Some(cover) = &row.cover {
            // The picture is decoded in the background. Growing before that would show a hole.
            let sharp = picture()
                .source_data(cover.clone())
                .on_opened(context.message(Message::Grow))
                .on_failed(context.message(Message::Grow));
            parts.push(keyed("sharp", sharp));
        }
        if let Some(backdrops) = &open.backdrops {
            // The most blurred one lies above the others, so each step only takes one away. The one
            // of an error lies above them all.
            let order = (0..STEPS).rev().chain([STEPS]);
            for index in order {
                let is_shown = match index {
                    STEPS => is_failed,
                    _ => step.is_some_and(|step| index >= step),
                };
                let layer = Border::new()
                    // Windows decodes no picture with the opacity 0.
                    .opacity(if is_shown && is_large { 1.0 } else { 0.01 })
                    .opacity_transition(self.time(BLURRING))
                    .content(picture().source_data(backdrops[index].clone()));
                parts.push(keyed(index, layer));
            }
        }
        let zoomed = Border::new()
            .scale(zoom, zoom)
            .scale_transition(self.time(ZOOMING))
            .content(Grid::new().keyed_children(parts));
        let cover = Border::new()
            .canvas_left(hero.x)
            .canvas_top(hero.y)
            .width(hero.width)
            .height(hero.height)
            // As large as the 6 of the tile when it lies over it.
            .corner_radius(match open.phase {
                Phase::Filled => 0.0,
                _ => 6.0 / over_tile.0.max(0.01),
            })
            .background(Color::rgb(0, 0, 0))
            .opacity(if open.phase == Phase::AtTile {
                0.01
            } else {
                1.0
            })
            .scale(scale, scale)
            .scale_transition(open.time)
            .translation(x, y)
            .translation_transition(open.time)
            .content(zoomed);
        // A grid would cut the cover off at its own size before the scale.
        Canvas::new()
            .is_hit_test_visible(false)
            .children((cover,))
            .into()
    }

    /// Makes the title bar and the card readable on every cover.
    pub fn veil(&self, layout: &Layout, open: &Open) -> View {
        let is_shown = matches!(open.phase, Phase::Growing | Phase::Filled);
        Border::new()
            .is_hit_test_visible(false)
            .opacity(if is_shown { 1.0 } else { 0.0 })
            .opacity_transition(self.time(VEIL))
            .content(self.drawings.veil(layout.window))
            .into()
    }

    pub fn card(
        &self,
        layout: &Layout,
        open: &Open,
        row: &Row,
        context: &mut ViewContext<Self>,
    ) -> View {
        let top = self.top_line(open, row, &self.open_run(), context);
        let mut parts = vec![keyed("top", top)];
        let run = self.drawn_run();
        let has_steps = match run {
            Run::Idle => false,
            Run::Going { .. } => !open.is_settled,
            Run::Waiting | Run::Failed { .. } => true,
        };
        if has_steps {
            parts.push(keyed("steps", self.steps(layout, open, &run)));
        }
        if let Run::Failed { reason, log, .. } = &run {
            let lines = self.log_lines(reason.as_deref(), log, context);
            parts.push(keyed("log", lines));
        }
        let card = Border::new()
            .corner_radius(8.0)
            .border_thickness(1.0)
            .border_brush(EDGE)
            .background(CARD)
            .content(StackPanel::new().keyed_children(parts));
        // It goes faster than it comes.
        let (fade, slide) = match open.has_card {
            true => (250, 400),
            false => (120, 167),
        };
        Border::new()
            .element_ref(&self.card)
            .is_tab_stop(true)
            .automation_name(&row.name)
            .automation_id("card")
            .width(layout.card)
            .margin(Thickness::new(0.0, 0.0, 0.0, 28.0))
            .horizontal_alignment(HorizontalAlignment::Center)
            .vertical_alignment(VerticalAlignment::Bottom)
            .is_hit_test_visible(open.has_card)
            .opacity(if open.has_card { 1.0 } else { 0.0 })
            .opacity_transition(self.time(Duration::from_millis(fade)))
            .translation(0.0, if open.has_card { 0.0 } else { 24.0 })
            .translation_transition(self.time(Duration::from_millis(slide)))
            .content(with_shadow(card.into(), 8.0, 32.0, 16.0, 89))
            .into()
    }

    /// The name of the game and what the player can do now.
    fn top_line(
        &self,
        open: &Open,
        row: &Row,
        run: &Run,
        context: &mut ViewContext<Self>,
    ) -> Border {
        let name = TextBlock::new()
            .text(&row.name)
            .font_family("Segoe UI Variable Display, Segoe UI")
            .font_size(20.0)
            .line_height(28.0)
            .font_weight(FontWeight::SEMI_BOLD)
            .foreground(WHITE)
            .text_trimming(TextTrimming::CharacterEllipsis)
            .vertical_alignment(VerticalAlignment::Center)
            .automation_id("game")
            .automation_heading_level(AutomationHeadingLevel::Level1);

        let mut buttons: Vec<KeyedView> = Vec::new();
        if run.is_running() {
            buttons.push(keyed("kill", self.kill_button(open, context)));
            if run.is_played() {
                let show = accent_button(icons::SHOW, self.text(Label::Show))
                    .automation_id("show")
                    .on_click(context.message(Message::Show));
                buttons.push(keyed("show", show));
            }
            if *run == Run::Waiting {
                let play = accent_button(icons::PLAY, self.text(Label::WithoutHeadset))
                    .automation_id("without-headset")
                    .on_click(context.message(Message::WithoutHeadset));
                buttons.push(keyed("without-headset", play));
            }
        } else if let Run::Failed { .. } = run {
            buttons.push(keyed("retry", self.retry_buttons(row, context)));
        } else {
            let play = accent_button(icons::PLAY, self.text(Label::Play))
                .automation_id("play")
                .on_click(context.message(Message::Again));
            buttons.push(keyed("play", play));
        }
        let buttons = StackPanel::new()
            .grid_column(1)
            .orientation(Orientation::Horizontal)
            .spacing(8.0)
            .vertical_alignment(VerticalAlignment::Center)
            .keyed_children(buttons);
        Border::new()
            .min_height(64.0)
            .padding(Thickness::new(20.0, 12.0, 12.0, 12.0))
            .content(
                Grid::new()
                    .columns([GridLength::STAR, GridLength::Auto])
                    .column_spacing(8.0)
                    .children((name, buttons)),
            )
    }

    /// Ends the game. While the player may be playing it, only the second click does. The button is
    /// red only while it waits for that click.
    fn kill_button(&self, open: &Open, context: &mut ViewContext<Self>) -> Border {
        // As it is, under the pointer and pressed. The first ones are those of a WinUI button on
        // something dark.
        let [usual, over, pressed] = match open.is_sure {
            false => [15, 21, 8].map(|alpha| Color::argb(alpha, 255, 255, 255)),
            true => [
                Color::rgb(0xc4, 0x2b, 0x1c),
                Color::rgb(0xb3, 0x27, 0x1a),
                Color::rgb(0xa4, 0x17, 0x0b),
            ],
        };
        let size = if open.is_beating { 1.18 } else { 1.0 };
        let cross = Border::new()
            .scale(size, size)
            .scale_transition(self.time(BEAT))
            .content(glyph(icons::CROSS, 16.0).foreground(WHITE));
        let mut parts: Vec<View> = vec![cross.into()];
        if open.is_sure {
            parts.push(word(self.text(Label::Kill)).foreground(WHITE).into());
        }
        let name = self.text(Label::KillGame);
        let overrides = ResourceOverrides::new()
            .set("ButtonBackgroundPointerOver", over)
            .set("ButtonBackgroundPressed", pressed)
            .set("ButtonForeground", WHITE)
            .set("ButtonForegroundPointerOver", WHITE)
            .set("ButtonForegroundPressed", WHITE);
        let button = Button::new()
            .resource_overrides(overrides)
            .background(usual)
            .height(32.0)
            .padding(Thickness::xy(8.0, 0.0))
            .automation_name(name)
            .automation_id("kill")
            .on_click(context.message(Message::Kill))
            .content(side_by_side(parts))
            .tooltip(name);
        Border::new()
            .on_lost_focus(context.callback(|_: FocusEventInfo| Message::KillUnfocused))
            .content(button)
    }

    /// Two buttons that look like one. The library's own one can be neither blue nor have a name
    /// for each half.
    fn retry_buttons(&self, row: &Row, context: &mut ViewContext<Self>) -> StackPanel {
        let corners = |left, right| {
            let corners = CornerRadius::new(left, right, right, left);
            ResourceOverrides::new().set("ControlCornerRadius", corners)
        };
        let retry = accent_button(icons::RETRY, self.text(Label::Retry))
            .resource_overrides(corners(4.0, 0.0))
            .automation_id("retry")
            .on_click(context.message(Message::Again));
        let list = List::Retry;
        let key = self.list_key(&list);
        let name = self.text(Label::RetryOn);
        let runtimes = self.runtime_list(row.runtime.as_deref(), 236.0, &list, context);
        let other = Button::new()
            .style(ButtonStyle::Accent)
            .resource_overrides(corners(0.0, 4.0))
            .height(32.0)
            .padding(Thickness::xy(7.0, 0.0))
            .automation_name(name)
            .automation_id("retry-on")
            .on_click(context.message(Message::ListOpened(list)))
            .content(glyph(icons::CHEVRON, 12.0))
            .flyout_with(flyout(236.0, runtimes).placement(FlyoutPlacement::Bottom))
            .tooltip(name);
        StackPanel::new()
            .orientation(Orientation::Horizontal)
            .spacing(1.0)
            .keyed_children([keyed("retry", retry), keyed(key, other)])
    }

    /// The four steps of a start with the lines between them.
    fn steps(&self, layout: &Layout, open: &Open, run: &Run) -> View {
        let (done, failed, is_flat) = match *run {
            Run::Going { done, had_window } => (done, None, done == 1 && had_window),
            Run::Failed { done, step, .. } => (done, Some(step), false),
            Run::Idle | Run::Waiting => (0, None, false),
        };
        let ring = match failed {
            None if *run == Run::Waiting => Some(STEPS - 1),
            // The game plays on the monitor and may never go on.
            None if !is_flat => start::ring(open.shown, done),
            _ => None,
        };
        let names = self.step_names();
        let mut parts: Vec<View> = Vec::new();
        for (step, name) in names.iter().enumerate() {
            if step > 0 {
                let is_filled = start::is_line_filled(open.shown, step - 1);
                parts.push(self.step_line(layout.step_line, is_filled).into());
            }
            let state = if failed == Some(step) {
                Label::StepFailed
            } else if start::is_circle_filled(open.shown, step) {
                Label::StepDone
            } else if ring == Some(step) {
                Label::StepNow
            } else {
                Label::StepWaits
            };
            parts.push(self.step(step, name, state));
        }
        let (side, below) = if layout.is_narrow {
            (18.0, 18.0)
        } else {
            (28.0, 20.0)
        };
        let steps = Border::new()
            .padding(Thickness::new(side, 4.0, side, below))
            // Without a background its tooltip would show only over the circles.
            .background(Color::transparent())
            .content(
                StackPanel::new()
                    .orientation(Orientation::Horizontal)
                    .horizontal_alignment(HorizontalAlignment::Center)
                    .children(parts),
            );
        let hint = match run {
            Run::Waiting => Label::WaitsForHeadset,
            _ if is_flat => Label::NoLibOvr,
            _ => return steps.into(),
        };
        let text = self.text(hint);
        steps.automation_help_text(text).tooltip(text)
    }

    fn step(&self, step: usize, name: &str, state: Label) -> View {
        let colours = &self.dark;
        let is_filled = state == Label::StepDone;
        let has_ring = state == Label::StepNow;
        let colour = match state {
            Label::StepDone => colours.on_accent,
            Label::StepNow => colours.text,
            Label::StepFailed => colours.critical,
            _ => colours.muted,
        };
        let state_text = self.text(state);
        let id = format!("step{step}");
        let (icon, size) = icons::STEPS[step];
        let icon = named_glyph(icon, name, size, colour)
            .automation_id(id)
            .automation_help_text(state_text);
        let circle = || Border::new().corner_radius(20.0);
        let outline = match state {
            Label::StepFailed => colours.critical,
            _ => colours.line,
        };
        let mut parts = vec![
            keyed(
                "outline",
                circle()
                    .border_thickness(1.5)
                    .border_brush(outline)
                    .background(Color::transparent()),
            ),
            keyed(
                "filled",
                circle()
                    .background(colours.accent)
                    .opacity(if is_filled { 1.0 } else { 0.0 })
                    .opacity_transition(self.time(CIRCLE)),
            ),
            keyed("icon", icon),
        ];
        if has_ring {
            let ring = ProgressRing::new()
                .width(50.0)
                .height(50.0)
                .margin(-5.0)
                .is_active(true)
                .automation_name(name)
                .automation_id("ring");
            parts.push(keyed("ring", ring));
        }
        Grid::new()
            .width(40.0)
            .height(40.0)
            .keyed_children(parts)
            .tooltip(name)
    }

    /// Fills from the left: the whole filled line moves in, and the empty one cuts it off. A scale
    /// from 0 would not do, because Windows may hide such a part without any motion.
    fn step_line(&self, width: f64, is_filled: bool) -> Border {
        let filled = Border::new()
            .background(self.dark.accent)
            .translation(if is_filled { 0.0 } else { -width }, 0.0)
            .translation_transition(self.time(LINE));
        Border::new()
            .width(width)
            .height(2.0)
            // Only a border with round corners cuts off what lies outside.
            .corner_radius(1.0)
            .margin(Thickness::xy(8.0, 0.0))
            .vertical_alignment(VerticalAlignment::Center)
            .background(self.dark.line)
            .content(filled)
    }

    /// Why the start failed, and the end of the logs.
    fn log_lines(
        &self,
        reason: Option<&str>,
        log: &[LogLine],
        context: &mut ViewContext<Self>,
    ) -> Border {
        let mut texts: Vec<View> = Vec::new();
        if let Some(reason) = reason {
            let text = TextBlock::new()
                .text(reason)
                .automation_id("reason")
                .foreground(WHITE)
                .text_wrapping(TextWrapping::Wrap);
            texts.push(text.into());
        }
        if !log.is_empty() {
            // One text for all lines of one colour that follow each other.
            let blocks = log.chunk_by(|a, b| a.is_error == b.is_error).map(|lines| {
                let colour = match lines[0].is_error {
                    true => self.dark.critical,
                    false => self.dark.muted,
                };
                TextBlock::new()
                    .text(as_text(lines))
                    .font_family("Consolas")
                    .font_size(12.0)
                    .line_height(18.0)
                    .foreground(colour)
                    .text_wrapping(TextWrapping::Wrap)
                    .is_text_selection_enabled(true)
                    .into()
            });
            let lines = ScrollView::new()
                .element_ref(&self.log)
                .max_height(112.0)
                .automation_name(self.text(Label::Log))
                .automation_id("log")
                .horizontal_scroll_bar_visibility(ScrollingScrollBarVisibility::Hidden)
                .content(
                    StackPanel::new()
                        // The bar for scrolling lies on what is here.
                        .margin(Thickness::new(0.0, 0.0, 14.0, 0.0))
                        .children(blocks.collect::<Vec<View>>()),
                );
            texts.push(lines.into());
        }
        let button = |icon, label, id, message| {
            let name = self.text(label);
            Button::new()
                .style(ButtonStyle::Subtle)
                .width(40.0)
                .height(36.0)
                .padding(0.0)
                .vertical_alignment(VerticalAlignment::Top)
                .automation_name(name)
                .automation_id(id)
                .on_click(context.message(message))
                .content(glyph(icon, 16.0).foreground(WHITE))
                .tooltip(name)
        };
        let copy = button(icons::COPY, Label::Copy, "copy", Message::Copy);
        let folder = button(icons::FOLDER, Label::LogFolder, "folder", Message::Logs);
        let buttons = StackPanel::new()
            .grid_column(1)
            .orientation(Orientation::Horizontal)
            .spacing(8.0)
            .children((copy, folder));
        Border::new()
            .border_thickness(Thickness::new(0.0, 1.0, 0.0, 0.0))
            .border_brush(EDGE)
            .padding(Thickness::new(20.0, 12.0, 12.0, 12.0))
            .content(
                Grid::new()
                    .columns([GridLength::STAR, GridLength::Auto])
                    .column_spacing(8.0)
                    .children((StackPanel::new().spacing(8.0).children(texts), buttons)),
            )
    }

    /// Copies what the card says about an error.
    pub fn copy_log(&self) {
        let Run::Failed { reason, log, .. } = self.open_run() else {
            return;
        };
        let lines = as_text(&log);
        let parts: Vec<&str> = reason.iter().chain([&lines]).map(String::as_str).collect();
        let text = parts.join("\n").replace('\n', "\r\n");
        // In a thread of its own, because it waits for a program.
        std::thread::spawn(move || {
            if let Err(e) = copy(&text) {
                write_file(LOG_ERROR, &format!("cannot copy the log: {e}"));
            }
        });
    }
}

fn as_text(lines: &[LogLine]) -> String {
    let lines = lines
        .iter()
        .map(|line| format!("{}  {}", line.time, line.text));
    lines.collect::<Vec<_>>().join("\n")
}

/// Gives the text to the clipboard with a program of Windows that is there for this.
fn copy(text: &str) -> std::io::Result<()> {
    let mut clip = Program::new("clip.exe")
        .creation_flags(CREATE_NO_WINDOW.0)
        .stdin(Stdio::piped())
        .spawn()?;
    // The mark at the start tells it that this is UTF-16.
    let text = ['\u{feff}'].into_iter().chain(text.chars());
    let mut units = [0; 2];
    let bytes: Vec<u8> = text
        .flat_map(|c| c.encode_utf16(&mut units).to_vec())
        .flat_map(u16::to_le_bytes)
        .collect();
    if let Some(mut input) = clip.stdin.take() {
        input.write_all(&bytes)?;
    }
    clip.wait().map(drop)
}

fn word(text: &str) -> TextBlock {
    TextBlock::new()
        .text(text)
        .vertical_alignment(VerticalAlignment::Center)
}

fn side_by_side(parts: Vec<View>) -> StackPanel {
    StackPanel::new()
        .orientation(Orientation::Horizontal)
        .spacing(8.0)
        .children(parts)
}

fn accent_button(icon: &str, text: &str) -> Button {
    Button::new()
        .style(ButtonStyle::Accent)
        .height(32.0)
        .padding(Thickness::xy(12.0, 0.0))
        .automation_name(text)
        .content(side_by_side(vec![
            glyph(icon, 16.0).into(),
            word(text).into(),
        ]))
}
