//! The colours of the window, the icons of Windows that it shows, and the pictures that it draws
//! itself.

use std::cell::RefCell;
use std::collections::HashMap;

use windows::UI::ViewManagement::{UIColorType, UISettings};
use windows_reactor::*;

/// The colours for one scheme that the library has no brush for.
#[derive(Clone, Copy, PartialEq)]
pub struct Palette {
    pub text: Color,
    /// Texts and icons that matter less.
    pub muted: Color,
    /// The player's accent, as WinUI fills with it.
    pub accent: Color,
    pub on_accent: Color,
    pub warning: Color,
    pub critical: Color,
    pub success: Color,
    /// The area of a picture that is not there yet.
    pub bone: Color,
    /// Thin lines and outlines.
    pub line: Color,
    /// The plate of a tile under the pointer.
    pub plate: Color,
    /// The background of a flyout.
    pub flyout: Color,
}

impl Palette {
    pub fn new(scheme: ColorScheme) -> Self {
        let black = |alpha| Color::argb(alpha, 0, 0, 0);
        let white = |alpha| Color::argb(alpha, 255, 255, 255);
        match scheme {
            ColorScheme::Light => Self {
                text: black(228),
                muted: black(158),
                accent: accent(UIColorType::AccentDark1, Color::rgb(0, 95, 184)),
                on_accent: white(255),
                warning: Color::rgb(0x9d, 0x5d, 0),
                critical: Color::rgb(0xc4, 0x2b, 0x1c),
                success: Color::rgb(0x0f, 0x7b, 0x0f),
                bone: black(19),
                line: black(41),
                plate: black(11),
                flyout: Color::rgb(0xfb, 0xfb, 0xfb),
            },
            ColorScheme::Dark => Self {
                text: white(255),
                muted: white(200),
                accent: accent(UIColorType::AccentLight2, Color::rgb(0x60, 0xcd, 0xff)),
                on_accent: black(255),
                warning: Color::rgb(0xfc, 0xe1, 0),
                critical: Color::rgb(0xff, 0x99, 0xa4),
                success: Color::rgb(0x6c, 0xcb, 0x5f),
                bone: white(19),
                line: white(24),
                plate: white(18),
                flyout: Color::rgb(0x2c, 0x2c, 0x2c),
            },
        }
    }
}

fn accent(kind: UIColorType, usual: Color) -> Color {
    let colour = UISettings::new().and_then(|settings| settings.GetColorValue(kind));
    colour.map_or(usual, |c| Color::rgb(c.R, c.G, c.B))
}

pub const WHITE: Color = Color::rgb(255, 255, 255);

/// What lies on a cover: the play circle, its arrow and the pill.
pub const ON_COVER: Color = Color::argb(184, 20, 20, 22);

// The icons of Windows' own font.
pub const HEADSET: &str = "\u{F119}";
/// Lies on the headset that is not connected.
pub const OUT: &str = "\u{EB90}";
/// The runtime that Windows uses.
pub const SYSTEM: &str = "\u{E770}";
pub const PLAY: &str = "\u{E768}";
pub const PLUS: &str = "\u{E710}";
pub const MORE: &str = "\u{E712}";
pub const CHEVRON: &str = "\u{E70D}";
pub const LOG: &str = "\u{E9F9}";
/// The debug mode.
pub const BUG: &str = "\u{EBE8}";
pub const FOLDER: &str = "\u{E838}";
pub const COPY: &str = "\u{E8C8}";
pub const SHOW: &str = "\u{E8A7}";
pub const RETRY: &str = "\u{E72C}";
pub const CHECK: &str = "\u{E73E}";
pub const CROSS: &str = "\u{E711}";
/// Something that is there but switched off.
pub const POWER: &str = "\u{E7E8}";
pub const WARNING: &str = "\u{E7BA}";
pub const AWAY: &str = "\u{E8CD}";
/// The move from the old program, and what it adds and removes.
pub const IMPORT: &str = "\u{E8B5}";
pub const BIN: &str = "\u{E74D}";
/// Windows will ask.
pub const SHIELD: &str = "\u{EA18}";
pub const UPDATING: &str = "\u{E895}";
/// The four steps: the game, OxiVR, OpenXR and the headset.
/// With sizes that look the same: the monitor is a square, the others are only half as high as wide.
pub const STEPS: [(&str, f64); 4] = [
    ("\u{E7FC}", 22.0),
    ("\u{E71B}", 22.0),
    ("\u{E7F4}", 18.0),
    (HEADSET, 22.0),
];

const ICON_FONT: &str = "Segoe Fluent Icons, Segoe MDL2 Assets";

/// An icon of Windows' font that screen readers read by this name. `FontIcon` has no place in UI
/// Automation, a text has one.
pub fn named_glyph(glyph: &str, name: &str, size: f64, colour: impl Into<Brush>) -> TextBlock {
    TextBlock::new()
        .text(glyph)
        .automation_name(name)
        .font_family(ICON_FONT)
        .font_size(size)
        .foreground(colour)
        .horizontal_alignment(HorizontalAlignment::Center)
        .vertical_alignment(VerticalAlignment::Center)
}

/// An icon of Windows' font beside a text that already says the same.
pub fn glyph(glyph: &str, size: f64) -> FontIcon {
    FontIcon::new()
        .glyph(glyph)
        .font_size(size)
        .horizontal_alignment(HorizontalAlignment::Center)
        .vertical_alignment(VerticalAlignment::Center)
}

/// How many pictures stay. Some have the size of the window in them.
const KEPT: usize = 200;

/// The drawn pictures by their SVG text, so that the same one is not read again with every change
/// of the window.
#[derive(Default)]
pub struct Drawings(RefCell<HashMap<String, EncodedImage>>);

impl Drawings {
    /// The dashed outline of the tile that adds a game.
    pub fn dashes(&self, (width, height): (f64, f64), colour: Color) -> Image {
        const STROKE: f64 = 1.5;
        self.image(format!(
            "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 {width:.2} {height:.2}'>\
             <rect x='{x}' y='{x}' width='{:.2}' height='{:.2}' rx='6' fill='none' stroke='{}' \
             stroke-opacity='{:.3}' stroke-width='{STROKE}' stroke-dasharray='4 3'/></svg>",
            (width - STROKE).max(1.0),
            (height - STROKE).max(1.0),
            hex(colour),
            f64::from(colour.a) / 255.0,
            x = STROKE / 2.0,
        ))
        .stretch(Stretch::Fill)
    }

    /// The light band that runs over the skeleton while a game is added.
    pub fn band(&self, (width, height): (f64, f64), colour: Color) -> Image {
        let [from, to] = band_ends(width, height);
        let (hex, opacity) = (hex(colour), f64::from(colour.a) / 255.0);
        self.image(format!(
            "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 {width:.2} {height:.2}'>\
             <defs><linearGradient id='a' gradientUnits='userSpaceOnUse' \
             x1='{:.2}' y1='{:.2}' x2='{:.2}' y2='{:.2}'>\
             <stop offset='0.3' stop-color='{hex}' stop-opacity='0'/>\
             <stop offset='0.5' stop-color='{hex}' stop-opacity='{opacity:.3}'/>\
             <stop offset='0.7' stop-color='{hex}' stop-opacity='0'/>\
             </linearGradient></defs>\
             <rect width='{width:.2}' height='{height:.2}' fill='url(#a)'/></svg>",
            from.0, from.1, to.0, to.1
        ))
        .stretch(Stretch::Fill)
        .width(width)
        .height(height)
    }

    /// Dark at the top and at the bottom of an open cover. Windows keeps the shape of a drawing
    /// whatever it says itself, so this one has the shape of the window.
    pub fn veil(&self, (width, height): (f64, f64)) -> Image {
        self.image(format!(
            "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 {width:.2} {height:.2}'>\
             <defs><linearGradient id='a' x1='0' y1='0' x2='0' y2='1'>\
             <stop offset='0' stop-color='#000000' stop-opacity='0.55'/>\
             <stop offset='0.22' stop-color='#000000' stop-opacity='0'/>\
             <stop offset='0.45' stop-color='#000000' stop-opacity='0'/>\
             <stop offset='1' stop-color='#000000' stop-opacity='0.6'/>\
             </linearGradient></defs>\
             <rect width='{width:.2}' height='{height:.2}' fill='url(#a)'/></svg>"
        ))
        .stretch(Stretch::Fill)
    }

    fn image(&self, svg: String) -> Image {
        let mut made = self.0.borrow_mut();
        if made.len() >= KEPT {
            made.clear();
        }
        let image = made
            .entry(svg)
            .or_insert_with_key(|svg| EncodedImage::new(svg.as_bytes()));
        Image::new().source_svg(image.clone())
    }
}

/// Where the gradient of the band begins and ends: at 100 degrees, so that its lines touch two
/// corners, as in CSS.
fn band_ends(width: f64, height: f64) -> [(f64, f64); 2] {
    let (sin, cos) = 100_f64.to_radians().sin_cos();
    let (x, y) = (sin, -cos);
    let half = (width * x.abs() + height * y.abs()) / 2.0;
    [-half, half].map(|way| (width / 2.0 + way * x, height / 2.0 + way * y))
}

fn hex(colour: Color) -> String {
    format!("#{:02x}{:02x}{:02x}", colour.r, colour.g, colour.b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_band_leans_like_the_design() {
        let [(x1, y1), (x2, y2)] = band_ends(280.0, 160.0);
        assert!(x1 < 0.0 && x2 > 280.0 && y1 < y2);
        assert!((x1 + x2 - 280.0).abs() < 1e-6 && (y1 + y2 - 160.0).abs() < 1e-6);
        let angle = (x2 - x1).atan2(y1 - y2).to_degrees();
        assert!((angle - 100.0).abs() < 1e-6, "{angle}");
    }

    #[test]
    fn colours_as_svg_wants_them() {
        assert_eq!(hex(Color::argb(1, 0, 0x9d, 255)), "#009dff");
    }
}
