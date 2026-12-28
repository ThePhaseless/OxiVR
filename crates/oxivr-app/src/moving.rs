//! The page that offers the move from Revive or Revived: what it adds, what it removes and how it
//! went.

use std::path::Path;

use oxivr_library::layout::{Layout, TITLE_BAR};
use oxivr_library::revive::Old;
use oxivr_library::texts::{Label, move_title, uninstall_old};
use windows_reactor::*;

use crate::icons::{self, glyph, named_glyph};
use crate::window::{Message, Window, with_shadow};
use crate::worker::{Move, Part};

/// The space between the edge of the card and what is on it.
const SIDE: f64 = 20.0;

impl Window {
    pub fn move_page(
        &self,
        layout: &Layout,
        old: &Old,
        moving: &Move,
        context: &mut ViewContext<Self>,
    ) -> View {
        let title = move_title(&old.name, self.language);
        let head = Grid::new()
            .columns([GridLength::Auto, GridLength::STAR])
            .column_spacing(12.0)
            .children((
                glyph(icons::IMPORT, 20.0),
                TextBlock::new()
                    .grid_column(1)
                    .text(&title)
                    .font_family("Segoe UI Variable Display, Segoe UI")
                    .font_size(20.0)
                    .line_height(28.0)
                    .font_weight(FontWeight::SEMI_BOLD)
                    .text_trimming(TextTrimming::CharacterEllipsis)
                    .automation_heading_level(AutomationHeadingLevel::Level1),
            ));
        let mut parts = vec![keyed("head", head)];

        let mut groups = Vec::new();
        if !old.games.is_empty() {
            let names = old.games.iter().map(|game| {
                let stem = || Path::new(&game.path).file_stem().unwrap_or_default();
                let name = game.name.clone();
                let name = name.unwrap_or_else(|| stem().to_string_lossy().into_owned());
                self.name_line(&name).tooltip(&game.path)
            });
            let group = self.group(Part::Games, moving, names.collect());
            groups.push(keyed("games", group));
        }
        if !old.hooks.is_empty() {
            let names = old.hooks.iter().map(|exe| self.name_line(exe).into());
            let group = self.group(Part::Hooks, moving, names.collect());
            groups.push(keyed("hooks", group));
        }
        if !old.manifests.is_empty() {
            let group = self.group(Part::SteamVr, moving, Vec::new());
            groups.push(keyed("steamvr", group));
        }
        if !groups.is_empty() {
            // The rest of the card takes up to 240, so its buttons stay in the smallest window.
            let height = (layout.window.1 - TITLE_BAR - 240.0).clamp(80.0, 260.0);
            let groups = ScrollView::new()
                .max_height(height)
                .horizontal_scroll_bar_visibility(ScrollingScrollBarVisibility::Hidden)
                .content(
                    StackPanel::new()
                        .spacing(12.0)
                        // The bar for scrolling lies on what is here.
                        .margin(Thickness::new(0.0, 0.0, 14.0, 0.0))
                        .keyed_children(groups),
                );
            parts.push(keyed("groups", groups));
        }
        let is_removing = !(old.hooks.is_empty() && old.manifests.is_empty());
        if is_removing && is_untouched(old, moving) {
            parts.push(keyed("no return", self.no_return()));
        }
        parts.push(keyed("buttons", self.move_buttons(old, moving, context)));

        let card = Border::new()
            .corner_radius(8.0)
            .border_thickness(1.0)
            .border_brush(self.colours.line)
            .background(self.colours.flyout)
            .padding(SIDE)
            .content(StackPanel::new().spacing(16.0).keyed_children(parts));
        Border::new()
            .element_ref(&self.page)
            .is_tab_stop(true)
            .automation_name(&title)
            .automation_id("move")
            .width(layout.card)
            .margin(Thickness::new(0.0, TITLE_BAR, 0.0, 0.0))
            .horizontal_alignment(HorizontalAlignment::Center)
            .vertical_alignment(VerticalAlignment::Center)
            .content(with_shadow(card.into(), 8.0, 32.0, 16.0, 89))
            .into()
    }

    /// What screen readers say when the move has ended.
    pub fn move_result(&self, moving: &Move) -> Option<String> {
        match moving {
            Move::Offered | Move::Running => None,
            Move::Done => Some(self.text(Label::StepDone).to_owned()),
            Move::Failed((part, reason)) => {
                let (title, failed) = (self.text(title(*part)), self.text(Label::StepFailed));
                let reason = reason.map(|reason| self.text(reason)).unwrap_or_default();
                Some(format!("{title}: {failed}. {reason}"))
            }
        }
    }

    fn name_line(&self, name: &str) -> TextBlock {
        TextBlock::new()
            .text(name)
            .foreground(self.colours.muted)
            .text_trimming(TextTrimming::CharacterEllipsis)
    }

    /// One part of the move: what happens to these names, and how it went.
    fn group(&self, part: Part, moving: &Move, names: Vec<View>) -> View {
        let colours = &self.colours;
        let (icon, id) = match part {
            Part::Games => (icons::PLUS, "move-games"),
            Part::Hooks => (icons::BIN, "move-hooks"),
            Part::SteamVr => (icons::BIN, "move-steamvr"),
        };
        let state = state(part, moving);
        let state_text = self.text(state);
        let mark = match state {
            Label::StepDone => Some((icons::CHECK, state_text, colours.success)),
            Label::StepFailed => Some((icons::CROSS, state_text, colours.critical)),
            _ if part == Part::Hooks => {
                Some((icons::SHIELD, self.text(Label::MoveAsks), colours.muted))
            }
            _ => None,
        };
        let title = TextBlock::new()
            .text(self.text(title(part)))
            .font_weight(FontWeight::SEMI_BOLD)
            .automation_id(id)
            .automation_help_text(state_text);
        let mut lines: Vec<View> = vec![title.into()];
        lines.extend(names);
        if let Move::Failed((failed, Some(reason))) = moving
            && *failed == part
        {
            let reason = TextBlock::new()
                .text(self.text(*reason))
                .automation_id("move-reason")
                .foreground(colours.critical)
                .text_wrapping(TextWrapping::Wrap);
            lines.push(reason.into());
        }
        let mut parts = vec![
            keyed(
                "icon",
                glyph(icon, 16.0)
                    .foreground(colours.muted)
                    .vertical_alignment(VerticalAlignment::Top)
                    .margin(Thickness::new(2.0, 2.0, 2.0, 0.0)),
            ),
            keyed(
                "lines",
                StackPanel::new()
                    .grid_column(1)
                    .spacing(2.0)
                    .children(lines),
            ),
        ];
        if let Some((icon, name, colour)) = mark {
            let mark = named_glyph(icon, name, 16.0, colour).tooltip(name);
            let mark = Border::new()
                .grid_column(2)
                .vertical_alignment(VerticalAlignment::Top)
                .margin(Thickness::new(0.0, 2.0, 0.0, 0.0))
                .content(mark);
            // With the icon in the key, because the tooltip changes with it.
            parts.push(keyed(format!("mark {icon}"), mark));
        }
        Grid::new()
            .columns([GridLength::Auto, GridLength::STAR, GridLength::Auto])
            .column_spacing(12.0)
            .keyed_children(parts)
            .into()
    }

    fn no_return(&self) -> Grid {
        Grid::new()
            .columns([GridLength::Auto, GridLength::STAR])
            .column_spacing(12.0)
            .children((
                glyph(icons::WARNING, 16.0)
                    .foreground(self.colours.warning)
                    .vertical_alignment(VerticalAlignment::Top)
                    .margin(Thickness::new(2.0, 2.0, 2.0, 0.0)),
                TextBlock::new()
                    .grid_column(1)
                    .text(self.text(Label::MoveNoReturn))
                    .text_wrapping(TextWrapping::Wrap),
            ))
    }

    fn move_buttons(&self, old: &Old, moving: &Move, context: &mut ViewContext<Self>) -> View {
        let mut parts: Vec<KeyedView> = Vec::new();
        let button = |text: &str, id, message| {
            Button::new()
                .height(32.0)
                .padding(Thickness::xy(12.0, 0.0))
                .automation_name(text)
                .automation_id(id)
                .on_click(context.message(message))
                .content(TextBlock::new().text(text))
        };
        let later = |label| {
            keyed(
                "later",
                button(self.text(label), "move-later", Message::Back),
            )
        };
        let is_over = *moving == Move::Done || !old.has_changes();
        if *moving == Move::Running {
            let ring = ProgressRing::new()
                .width(24.0)
                .height(24.0)
                .is_active(true)
                .automation_name(self.text(Label::StepNow));
            parts.push(keyed("ring", ring));
        } else if is_over {
            parts.push(later(Label::Keep));
            if old.uninstaller.is_some() {
                let text = uninstall_old(&old.name, self.language);
                let uninstall = button(&text, "move-uninstall", Message::UninstallOld);
                let uninstall = uninstall.style(ButtonStyle::Accent);
                parts.push(keyed("uninstall", uninstall));
            }
        } else {
            let label = match moving {
                Move::Failed(_) => Label::Retry,
                _ => Label::Move,
            };
            let start = button(self.text(label), "move-start", Message::Move);
            parts.push(later(Label::NotNow));
            parts.push(keyed("start", start.style(ButtonStyle::Accent)));
        }
        StackPanel::new()
            // The ring is smaller than the buttons.
            .height(32.0)
            .orientation(Orientation::Horizontal)
            .horizontal_alignment(HorizontalAlignment::Right)
            .spacing(8.0)
            .keyed_children(parts)
            .into()
    }
}

fn title(part: Part) -> Label {
    match part {
        Part::Games => Label::MoveGames,
        Part::Hooks => Label::MoveHooks,
        Part::SteamVr => Label::MoveSteamVr,
    }
}

/// How far this part of the move is, in the words of the steps of a start.
fn state(part: Part, moving: &Move) -> Label {
    match *moving {
        Move::Offered => Label::StepWaits,
        Move::Running => Label::StepNow,
        Move::Done => Label::StepDone,
        Move::Failed((failed, _)) if failed == part => Label::StepFailed,
        // This one stops the move before its first step.
        Move::Failed((_, Some(Label::StartNormally))) => Label::StepWaits,
        Move::Failed((failed, _)) if part < failed => Label::StepDone,
        Move::Failed(_) => Label::StepWaits,
    }
}

/// Whether no part that the page shows is done. A part without anything in it does not count.
fn is_untouched(old: &Old, moving: &Move) -> bool {
    let parts = [
        (Part::Hooks, old.hooks.is_empty()),
        (Part::Games, old.games.is_empty()),
        (Part::SteamVr, old.manifests.is_empty()),
    ];
    parts
        .iter()
        .all(|(part, is_empty)| *is_empty || state(*part, moving) != Label::StepDone)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_shown_parts_can_be_done() {
        let mut old = Old {
            manifests: vec!["app.vrmanifest".to_owned()],
            ..Old::default()
        };
        let failed = Move::Failed((Part::Games, None));
        assert!(is_untouched(&old, &Move::Offered));
        assert!(is_untouched(&old, &failed), "there were no hooks");
        assert!(!is_untouched(&old, &Move::Done));
        old.hooks.push("a.exe".to_owned());
        assert!(!is_untouched(&old, &failed));
    }

    #[test]
    fn states_of_the_parts() {
        let states = |moving| {
            [Part::Hooks, Part::Games, Part::SteamVr].map(|part| match state(part, &moving) {
                Label::StepWaits => "waits",
                Label::StepNow => "now",
                Label::StepDone => "done",
                Label::StepFailed => "failed",
                _ => "",
            })
        };
        assert_eq!(states(Move::Offered), ["waits"; 3]);
        assert_eq!(states(Move::Running), ["now"; 3]);
        assert_eq!(states(Move::Done), ["done"; 3]);
        let failed = |part, reason| states(Move::Failed((part, reason)));
        assert_eq!(
            failed(Part::Hooks, Some(Label::HooksStay)),
            ["failed", "waits", "waits"]
        );
        assert_eq!(failed(Part::Games, None), ["done", "failed", "waits"]);
        assert_eq!(
            failed(Part::SteamVr, Some(Label::SteamVrSilent)),
            ["done", "done", "failed"]
        );
        assert_eq!(
            failed(Part::SteamVr, Some(Label::StartNormally)),
            ["waits", "waits", "failed"],
            "nothing was changed"
        );
    }
}
