//! The shelf: a tile for each game, and the skeleton that adds one.

use std::time::Duration;

use oxivr_library::games::State;
use oxivr_library::layout::{Layout, TITLE_BAR};
use oxivr_library::runtimes;
use oxivr_library::texts::{Label, cut, play_name, state_name};
use windows_reactor::*;

use crate::icons::{self, ON_COVER, WHITE, glyph, named_glyph};
use crate::window::{
    ADD, BAND, List, Message, Phase, Renaming, USE, Window, flyout, is_chosen, with_shadow,
};
use crate::worker::Row;

/// The shelf goes and comes.
const SHELF: Duration = Duration::from_millis(167);
/// A picture under a pressed button.
const PRESS: Duration = Duration::from_millis(167);
/// What shows only under the pointer.
const FADE: Duration = Duration::from_millis(150);

/// The longest name of a runtime in a menu.
const MENU_NAME: usize = 40;

/// The space between the plate of a tile and its picture.
const INSET: f64 = 8.0;

impl Window {
    pub fn shelf(&self, layout: &Layout, context: &mut ViewContext<Self>) -> View {
        let games = self.rows().iter();
        let mut cells: Vec<KeyedView> = games
            .map(|row| keyed(row.key.as_str(), self.cell(layout, row, context)))
            .collect();
        cells.push(keyed(ADD, self.skeleton(layout, context)));
        let below = if layout.is_narrow { 16.0 } else { 24.0 };
        let grid = VariableSizedWrapGrid::new()
            .margin(Thickness::new(
                layout.grid_x(),
                layout.grid_y(),
                0.0,
                below - layout.gap / 2.0,
            ))
            .horizontal_alignment(HorizontalAlignment::Left)
            // A little more, because a rounded sum of the cells could need one more column.
            .width(layout.cell.0 * layout.columns as f64 + 0.5)
            .orientation(Orientation::Horizontal)
            .item_width(layout.cell.0)
            .item_height(layout.cell.1)
            .keyed_children(cells);
        let phase = self.open.as_ref().map(|open| open.phase);
        Border::new()
            .margin(Thickness::new(0.0, TITLE_BAR, 0.0, 0.0))
            .opacity(match phase {
                Some(Phase::Growing) => 0.0,
                // Windows decodes no picture with the opacity 0.
                _ if self.is_restoring => 0.01,
                _ => 1.0,
            })
            .opacity_transition(self.time(SHELF))
            .is_hit_test_visible(phase.is_none())
            .content(
                ScrollView::new()
                    .element_ref(&self.shelf)
                    .horizontal_scroll_bar_visibility(ScrollingScrollBarVisibility::Hidden)
                    .content(grid),
            )
            .into()
    }

    /// Does this cell show what is for the pointer or for the focus only?
    fn is_lit(&self, key: &str) -> bool {
        let pointer = self.pointer.borrow();
        let has_list = matches!(
            &self.open_list,
            Some(List::Once(other) | List::Menu(other)) if other == key
        );
        let is_focused = pointer.is_away && self.focused.as_deref() == Some(key);
        has_list || is_focused || pointer.over.as_deref() == Some(key)
    }

    /// The plate of a cell with everything on it.
    fn plate(
        &self,
        layout: &Layout,
        key: &str,
        parts: Vec<KeyedView>,
        context: &mut ViewContext<Self>,
    ) -> Border {
        let is_lit = self.is_lit(key) && key != ADD;
        let (focused, unfocused) = (key.to_owned(), key.to_owned());
        self.hovered(Border::new(), key, context)
            .margin(layout.gap / 2.0)
            .corner_radius(8.0)
            .background(match is_lit {
                true => self.colours.plate,
                // Without a background only the parts on it would be under the pointer.
                false => Color::transparent(),
            })
            .on_preview_key_down(self.cell_keys(key, context))
            .on_got_focus(
                context.callback(move |_: FocusEventInfo| Message::Focused(focused.clone())),
            )
            .on_lost_focus(
                context.callback(move |_: FocusEventInfo| Message::Unfocused(unfocused.clone())),
            )
            .content(Grid::new().keyed_children(parts))
    }

    /// The button of a cell: the picture and what is below it.
    fn tile(
        &self,
        key: &str,
        name: &str,
        picture: Border,
        below: View,
        context: &mut ViewContext<Self>,
    ) -> Button {
        let is_pressed = {
            let pointer = self.pointer.borrow();
            pointer.is_pressed && pointer.over.as_deref() == Some(key)
        };
        let scale = if is_pressed { 0.97 } else { 1.0 };
        let picture = picture
            .corner_radius(6.0)
            .scale(scale, scale)
            .scale_transition(self.time(PRESS));
        // Its button says that the event is done, so nobody outside of it sees it.
        let pressed = self.on_pointer(context, |pointer, info| {
            pointer.is_pressed = info.is_left_button_pressed;
        });
        let content = Border::new()
            .background(Color::transparent())
            .on_pointer_pressed(pressed)
            .content(StackPanel::new().children((picture, below)));
        let tile = Button::new()
            .style(ButtonStyle::Subtle)
            // The plate of the whole cell lights up instead.
            .resource_overrides(["", "PointerOver", "Pressed"].into_iter().fold(
                ResourceOverrides::new().set("ControlCornerRadius", CornerRadius::uniform(8.0)),
                |all, state| {
                    let clear = Color::transparent();
                    all.set(format!("SubtleButtonBackground{state}"), clear)
                        .set(format!("SubtleButtonBorderBrush{state}"), clear)
                },
            ))
            // The border of the button takes 1.
            .padding(Thickness::new(INSET - 1.0, INSET - 1.0, INSET - 1.0, 11.0))
            .horizontal_alignment(HorizontalAlignment::Stretch)
            .vertical_alignment(VerticalAlignment::Stretch)
            .horizontal_content_alignment(HorizontalAlignment::Left)
            .vertical_content_alignment(VerticalAlignment::Top)
            .automation_name(name)
            .automation_id("tile")
            .content(content);
        match self.tiles.get(key) {
            Some(reference) => tile.element_ref(reference),
            None => tile,
        }
    }

    fn cell(&self, layout: &Layout, row: &Row, context: &mut ViewContext<Self>) -> View {
        let is_lit = self.is_lit(&row.key);
        let can_play = row.state == State::Ready && !row.run.is_running();
        let (width, height) = layout.picture;

        let name = name_below(&row.name, width - 30.0);
        let picture = self.picture(layout, row, is_lit && can_play);
        let full_name = play_name(&row.name, self.language);
        let tile = self
            .tile(&row.key, &full_name, picture, name.into(), context)
            .on_click(context.message(Message::Open(row.key.clone(), None)));
        let mut parts = vec![keyed("tile", tile)];

        if can_play {
            let arrow = self.arrow(row, context);
            let arrow = Border::new()
                // Its middle is 52 beside the middle of the picture.
                .margin(Thickness::new(104.0, INSET + height / 2.0 - 16.0, 0.0, 0.0))
                .horizontal_alignment(HorizontalAlignment::Center)
                .vertical_alignment(VerticalAlignment::Top)
                .opacity(if is_lit { 1.0 } else { 0.0 })
                .opacity_transition(self.time(FADE))
                .is_hit_test_visible(is_lit)
                .content(Grid::new().keyed_children([arrow]));
            parts.push(keyed("arrow", arrow));
        }

        let list = List::Menu(row.key.clone());
        let dots = Button::new()
            .style(ButtonStyle::Subtle)
            .width(30.0)
            .height(30.0)
            .padding(0.0)
            .automation_name(self.text(Label::More))
            .automation_id("more")
            .on_click(context.message(Message::ListOpened(list)))
            .content(glyph(icons::MORE, 16.0))
            .menu(self.menu(row, context))
            .tooltip(self.text(Label::More));
        let dots = Border::new()
            .margin(Thickness::new(0.0, 0.0, 6.0, 6.0))
            .horizontal_alignment(HorizontalAlignment::Right)
            .vertical_alignment(VerticalAlignment::Bottom)
            .opacity(if is_lit { 1.0 } else { 0.0 })
            .is_hit_test_visible(is_lit)
            .content(dots);
        parts.push(keyed("more", dots));

        if let Some(Renaming { key, name, .. }) = &self.renaming
            && *key == row.key
        {
            parts.push(keyed("name", self.name_field(layout, name, context)));
        }
        self.plate(layout, &row.key, parts, context)
            .menu(self.menu(row, context))
    }

    /// The picture of a game with everything that lies on it.
    fn picture(&self, layout: &Layout, row: &Row, shows_play: bool) -> Border {
        let (width, height) = layout.picture;
        let mut parts: Vec<View> = Vec::new();
        if let Some(cover) = &row.cover {
            let is_ready = row.state == State::Ready;
            parts.push(
                Border::new()
                    .opacity(if is_ready { 1.0 } else { 0.45 })
                    .content(
                        Image::new()
                            .stretch(Stretch::UniformToFill)
                            .horizontal_alignment(HorizontalAlignment::Center)
                            .vertical_alignment(VerticalAlignment::Center)
                            .source_data(cover.clone()),
                    )
                    .into(),
            );
        }
        let play = Border::new()
            .width(54.0)
            .height(54.0)
            .corner_radius(27.0)
            .horizontal_alignment(HorizontalAlignment::Center)
            .vertical_alignment(VerticalAlignment::Center)
            .background(ON_COVER)
            .content(
                glyph(icons::PLAY, 26.0)
                    // The triangle looks too far to the left otherwise.
                    .margin(Thickness::new(4.0, 0.0, 0.0, 0.0))
                    .foreground(WHITE),
            );
        parts.push(
            Border::new()
                .background(Color::argb(46, 0, 0, 0))
                .opacity(if shows_play { 1.0 } else { 0.0 })
                .opacity_transition(self.time(FADE))
                .content(play)
                .into(),
        );
        parts.push(self.badge(row));
        if row.is_own {
            parts.push(self.pill(row, width));
        }
        parts.push(
            Border::new()
                .corner_radius(6.0)
                .border_thickness(1.0)
                .border_brush(Color::argb(56, 128, 128, 128))
                .is_hit_test_visible(false)
                .into(),
        );
        let is_away = self.open.as_ref().filter(|open| open.key == row.key);
        Border::new()
            .width(width)
            .height(height)
            .horizontal_alignment(HorizontalAlignment::Left)
            .opacity(match is_away.map(|open| open.phase) {
                None | Some(Phase::AtTile) => 1.0,
                // The cover is on its way back, and Windows decodes no picture with the opacity 0.
                Some(Phase::Leaving) => 0.01,
                Some(_) => 0.0,
            })
            .content(Grid::new().children(parts))
    }

    /// The state of a game that is not simply ready.
    fn badge(&self, row: &Row) -> View {
        let colours = &self.colours;
        let badge: Option<(View, &str, Color)> = if row.run.is_played() {
            let name = self.text(Label::RunsNow);
            let icon =
                named_glyph(icons::HEADSET, name, 20.0, colours.on_accent).automation_id("badge");
            Some((icon.into(), name, colours.accent))
        } else if row.run.is_running() {
            let name = self.text(Label::StartsNow);
            let ring = ProgressRing::new()
                .width(16.0)
                .height(16.0)
                .is_active(true)
                .automation_name(name)
                .automation_id("badge");
            Some((ring.into(), name, colours.flyout))
        } else {
            let icon = match row.state {
                State::Ready => None,
                State::Away => Some(icons::AWAY),
                State::Updating => Some(icons::UPDATING),
                State::FileMissing | State::Not64Bit => Some(icons::WARNING),
            };
            icon.map(|icon| {
                let name = state_name(&row.state, self.language);
                let icon = named_glyph(icon, name, 20.0, colours.text).automation_id("badge");
                (icon.into(), name, colours.flyout)
            })
        };
        let is_there = badge.is_some();
        let content: View = match badge {
            None => Grid::new().into(),
            Some((icon, name, colour)) => {
                let circle = Border::new()
                    .corner_radius(15.0)
                    .background(colour)
                    .content(icon)
                    .tooltip(name);
                with_shadow(circle, 15.0, 6.0, 2.0, 64).into()
            }
        };
        Border::new()
            .width(30.0)
            .height(30.0)
            .margin(Thickness::new(0.0, 0.0, 8.0, 8.0))
            .horizontal_alignment(HorizontalAlignment::Right)
            .vertical_alignment(VerticalAlignment::Bottom)
            .opacity(if is_there { 1.0 } else { 0.0 })
            .opacity_transition(self.time(FADE))
            .content(content)
            .into()
    }

    /// The runtime of a game that has its own.
    fn pill(&self, row: &Row, width: f64) -> View {
        let icon = glyph(icons::HEADSET, 14.0).foreground(WHITE);
        // Without the sides, the icon and the space behind it.
        let most = (width - 54.0 - 16.0 - 20.0).max(1.0);
        let name = TextBlock::new()
            .text(self.runtime_name(row.runtime.as_deref()))
            .automation_id("own-runtime")
            .font_size(12.0)
            .line_height(16.0)
            .foreground(WHITE)
            .max_width(most)
            .text_trimming(TextTrimming::CharacterEllipsis)
            .vertical_alignment(VerticalAlignment::Center);
        Border::new()
            .height(24.0)
            .margin(Thickness::new(8.0, 0.0, 0.0, 8.0))
            .padding(Thickness::new(7.0, 0.0, 9.0, 0.0))
            .corner_radius(12.0)
            .horizontal_alignment(HorizontalAlignment::Left)
            .vertical_alignment(VerticalAlignment::Bottom)
            .background(ON_COVER)
            .content(
                StackPanel::new()
                    .orientation(Orientation::Horizontal)
                    .spacing(6.0)
                    .children((icon, name)),
            )
            .into()
    }

    /// The arrow beside the play circle, for one start on another runtime.
    fn arrow(&self, row: &Row, context: &mut ViewContext<Self>) -> KeyedView {
        let list = List::Once(row.key.clone());
        let is_open = self.open_list.as_ref() == Some(&list);
        let colours = &self.colours;
        let overrides = ResourceOverrides::new()
            .set("ControlCornerRadius", CornerRadius::uniform(16.0))
            .set("SubtleButtonBackgroundPointerOver", colours.accent)
            .set("SubtleButtonBackgroundPressed", colours.accent)
            .set("SubtleButtonForeground", WHITE)
            .set("SubtleButtonForegroundPointerOver", colours.on_accent)
            .set("SubtleButtonForegroundPressed", colours.on_accent)
            .set("SubtleButtonBorderBrush", Color::transparent())
            .set("SubtleButtonBorderBrushPointerOver", Color::transparent())
            .set("SubtleButtonBorderBrushPressed", Color::transparent());
        let chevron = glyph(icons::CHEVRON, 12.0);
        let name = self.text(Label::PlayOn);
        let key = self.list_key(&list);
        let runtimes = self.runtime_list(row.runtime.as_deref(), 236.0, &list, context);
        let button = Button::new()
            .style(ButtonStyle::Subtle)
            .resource_overrides(overrides)
            .background(if is_open { colours.accent } else { ON_COVER })
            .width(32.0)
            .height(32.0)
            .padding(0.0)
            .automation_name(name)
            .automation_id("play-on")
            .on_click(context.message(Message::ListOpened(list)))
            .content(match is_open {
                true => chevron.foreground(colours.on_accent),
                false => chevron,
            })
            .flyout_with(flyout(236.0, runtimes).placement(FlyoutPlacement::Bottom))
            .tooltip(name);
        keyed(key, button)
    }

    fn menu(&self, row: &Row, context: &mut ViewContext<Self>) -> Menu {
        let chosen = row.runtime.as_deref();
        let all = self.view.as_ref().map_or(&[][..], |view| &view.runtimes);
        let items = runtimes::shown(all, chosen).map(|runtime| {
            let mut text = cut(&runtime.name, MENU_NAME);
            // An item has only a text.
            if runtime.library.is_none() {
                text = format!("\u{26A0} {text}");
            }
            if is_chosen(runtime, chosen) {
                text = format!("\u{2713} {text}");
            }
            MenuItem::item(format!("{USE}{}", runtime.file.display()), text)
        });
        let name = cut(&self.runtime_name(chosen), MENU_NAME);
        let runtime = format!("{}: {name}", self.text(Label::Runtime));
        let mut menu = vec![
            MenuItem::submenu("runtime", runtime, items),
            MenuItem::separator("line"),
            MenuItem::item("rename", self.text(Label::Rename)),
        ];
        if row.added {
            menu.push(MenuItem::item("remove", self.text(Label::Remove)));
        }
        let key = row.key.clone();
        let picked = move |item: Key| {
            Message::Menu(key.clone(), item.as_str().unwrap_or_default().to_owned())
        };
        Menu::new(menu, context.callback(picked))
    }

    /// The field over the name of a game.
    fn name_field(&self, layout: &Layout, name: &str, context: &mut ViewContext<Self>) -> Border {
        let done = context.callback(Message::NameDone);
        Border::new()
            .margin(Thickness::new(INSET, 0.0, INSET, 6.0))
            .width(layout.picture.0)
            .vertical_alignment(VerticalAlignment::Bottom)
            .on_preview_key_down(RoutedCallback::new(move |info: KeyEventInfo| {
                let is_end = [VirtualKey::ENTER, VirtualKey::ESCAPE].contains(&info.key);
                if is_end {
                    done.call(info.key == VirtualKey::ENTER);
                }
                is_end
            }))
            .on_lost_focus(context.callback(|_: FocusEventInfo| Message::NameUnfocused))
            .content(
                TextBox::new()
                    .element_ref(&self.name_field)
                    .text(name)
                    .automation_name(self.text(Label::Rename))
                    .automation_id("name")
                    .on_text_changed(
                        context.callback(|name: std::rc::Rc<str>| Message::Name(name.to_string())),
                    ),
            )
    }

    /// The last cell: a place for the next game.
    fn skeleton(&self, layout: &Layout, context: &mut ViewContext<Self>) -> View {
        let colours = &self.colours;
        let (width, height) = layout.picture;
        let bone_width = (width * 0.58).max(1.0);
        let mut parts: Vec<KeyedView> = Vec::new();
        if self.is_adding {
            parts.extend(self.band((width, height)));
        } else {
            let is_lit = self.is_lit(ADD);
            let colour = if is_lit { colours.text } else { colours.muted };
            let dashes = self.drawings.dashes((width, height), colours.line);
            parts.push(keyed("dashes", dashes));
            let plus = glyph(icons::PLUS, 28.0).foreground(colour);
            parts.push(keyed("plus", plus));
        }
        let picture = Border::new()
            .width(width)
            .height(height)
            .horizontal_alignment(HorizontalAlignment::Left)
            .background(colours.bone)
            .content(Grid::new().keyed_children(parts));
        let name = self.text(Label::Add);
        // Without a game on its way a bone would look as if something were loading.
        let below: View = if self.is_adding {
            Border::new()
                .width(bone_width)
                .height(12.0)
                .margin(Thickness::new(0.0, 12.0, 0.0, 4.0))
                .corner_radius(4.0)
                .horizontal_alignment(HorizontalAlignment::Left)
                .background(colours.bone)
                .content(Grid::new().keyed_children(self.band((bone_width, 12.0))))
                .into()
        } else {
            let colour = if self.is_lit(ADD) {
                colours.text
            } else {
                colours.muted
            };
            name_below(name, width).foreground(colour).into()
        };
        let tile = self
            .tile(ADD, name, picture, below, context)
            .on_click(context.message(Message::Add))
            .tooltip(name);
        self.plate(layout, ADD, vec![keyed("tile", tile)], context)
            .into()
    }

    /// The light that runs over a part of the skeleton of this size.
    fn band(&self, size: (f64, f64)) -> Option<KeyedView> {
        let goes = self.band?;
        // The picture around it cuts it off, so nobody sees how it jumps back.
        let band = Border::new()
            .translation(if goes { size.0 } else { -size.0 }, 0.0)
            .translation_transition(if goes { BAND } else { Duration::ZERO })
            .content(self.drawings.band(size, self.colours.bone));
        Some(keyed("band", band))
    }
}

/// The name below a picture.
fn name_below(name: &str, width: f64) -> TextBlock {
    TextBlock::new()
        .text(name)
        .margin(Thickness::new(0.0, 8.0, 0.0, 0.0))
        .width(width.max(1.0))
        .horizontal_alignment(HorizontalAlignment::Left)
        .font_weight(FontWeight::SEMI_BOLD)
        .font_size(14.0)
        .line_height(20.0)
        .text_trimming(TextTrimming::CharacterEllipsis)
}
