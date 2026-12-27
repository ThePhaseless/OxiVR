//! The pictures of the games: a cover, or else the icon of the program, and what stands behind an
//! open game.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use oxivr_core::abi::LOG_ERROR;
use oxivr_core::log::write_file;
use oxivr_library::games::{Game, State};
use oxivr_library::pixels::Picture;
use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICBitmapFrameDecode,
    IWICBitmapSource, IWICImagingFactory, WICBitmapInterpolationModeFant, WICConvertBitmapSource,
    WICDecodeMetadataCacheOnDemand, WICRect,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Shell::{
    SHDefExtractIconW, SHGSI_ICONLOCATION, SHGetStockIconInfo, SHSTOCKICONINFO, SIID_APPLICATION,
};
use windows::Win32::UI::WindowsAndMessaging::HICON;
use windows::core::{Error, HSTRING, Owned, PCWSTR, Param, Result as WinResult};
use windows_reactor::EncodedImage;

/// The pictures that we make ourselves have this size.
const SIZE: (u32, u32) = (640, 360);

/// An icon takes this part of the width.
const ICON: (u32, u32) = (128, 640);

/// Blue, green and red behind an icon.
const BACKGROUND: [u8; 3] = [0x50, 0x42, 0x3b];

/// The size of a backdrop, which is blurred anyway.
const BACKDROP: (u32, u32) = (SIZE.0 / 2, SIZE.1 / 2);

/// How much the backdrop is blurred while each step of a start goes on.
const BLUR: [usize; 4] = [7, 5, 3, 1];

/// How many backdrops a game has: one for each step, and the one of an error.
pub const BACKDROPS: usize = BLUR.len() + 1;

/// A file that may give the picture.
#[derive(Clone, PartialEq)]
struct Source {
    path: PathBuf,
    size: u64,
    time: Option<SystemTime>,
    /// The icon with this number, and no picture file.
    icon: Option<i32>,
}

#[derive(Clone)]
struct Made {
    usual: EncodedImage,
    /// For a game that cannot start. Made when it is needed.
    grey: Option<EncodedImage>,
}

pub struct Pictures {
    factory: IWICImagingFactory,
    /// By path. `None` when the file gives no picture.
    made: HashMap<PathBuf, (Source, Option<Made>)>,
}

impl Pictures {
    /// The thread must have started COM.
    pub fn new() -> WinResult<Self> {
        Ok(Self {
            factory: unsafe {
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
            }?,
            made: HashMap::new(),
        })
    }

    /// The picture of the tile. The same one comes back until its file changes.
    pub fn cover(&mut self, game: &Game) -> Option<EncodedImage> {
        let source = self.source(game)?;
        let grey = match &self.made.get(&source.path)?.1 {
            Some(made) if game.state == State::Ready => return Some(made.usual.clone()),
            Some(Made { grey: None, .. }) => {
                // A picture that cannot be read as a whole stays as it is.
                self.picture(&source, SIZE).ok()
            }
            made => return made.as_ref()?.grey.clone(),
        };
        let made = self.made.get_mut(&source.path)?.1.as_mut()?;
        let grey = grey.map(|picture| encoded(&picture.grey(1.0, 0.0)));
        made.grey = grey.or_else(|| Some(made.usual.clone()));
        made.grey.clone()
    }

    /// What stands behind an open game: one picture for each step of its start, then the one of an
    /// error.
    pub fn backdrops(&mut self, game: &Game) -> Option<[EncodedImage; BACKDROPS]> {
        let source = self.source(game)?;
        let sharp = self
            .picture(&source, BACKDROP)
            .inspect_err(|e| {
                let text = format!("cannot read {}: {e}", source.path.display());
                write_file(LOG_ERROR, &text);
            })
            .ok()?;
        let [a, b, c, d] = BLUR.map(|radius| encoded(&sharp.blurred(radius)));
        Some([a, b, c, d, encoded(&sharp.blurred(4).grey(0.6, 0.3))])
    }

    /// The best file that gives a picture. It is in `made` then.
    fn source(&mut self, game: &Game) -> Option<Source> {
        let files = sources(game).into_iter().chain(program_icon());
        files.into_iter().find(|source| self.is_usable(source))
    }

    fn is_usable(&mut self, source: &Source) -> bool {
        if let Some((old, made)) = self.made.get(&source.path)
            && old == source
        {
            return made.is_some();
        }
        let usual = match source.icon {
            Some(_) => self.picture(source, SIZE).map(|p| encoded(&p)),
            // The window reads the file itself, if Windows knows its kind.
            None => self
                .frame(&source.path)
                .and_then(|_| Ok(EncodedImage::new(fs::read(&source.path)?))),
        };
        let made = usual.ok().map(|usual| Made { usual, grey: None });
        let is_usable = made.is_some();
        self.made
            .insert(source.path.clone(), (source.clone(), made));
        is_usable
    }

    fn picture(&self, source: &Source, size: (u32, u32)) -> WinResult<Picture> {
        match source.icon {
            Some(index) => self.icon(&source.path, index, size),
            None => self.filled(&self.frame(&source.path)?, size),
        }
    }

    fn frame(&self, file: &Path) -> WinResult<IWICBitmapFrameDecode> {
        unsafe {
            self.factory
                .CreateDecoderFromFilename(
                    &HSTRING::from(file),
                    None,
                    GENERIC_READ,
                    WICDecodeMetadataCacheOnDemand,
                )?
                .GetFrame(0)
        }
    }

    /// The icon in the middle of a picture.
    fn icon(&self, file: &Path, index: i32, (width, height): (u32, u32)) -> WinResult<Picture> {
        let side = width * ICON.0 / ICON.1;
        let mut icon = HICON::default();
        let file = HSTRING::from(file);
        unsafe { SHDefExtractIconW(&file, index, 0, Some(&mut icon), None, side) }.ok()?;
        // Not an error of Windows, but a file without icons.
        if icon.is_invalid() {
            return Err(Error::empty());
        }
        // SAFETY: the new icon belongs only to us.
        let icon = unsafe { Owned::new(icon) };
        let icon = self.filled(
            &unsafe { self.factory.CreateBitmapFromHICON(*icon) }?,
            (side, side),
        )?;
        Ok(in_the_middle(&icon, width as usize, height as usize))
    }

    /// Scales the picture until it covers this size, and cuts off what is too much on two sides.
    fn filled(
        &self,
        picture: impl Param<IWICBitmapSource>,
        (width, height): (u32, u32),
    ) -> WinResult<Picture> {
        let format = &GUID_WICPixelFormat32bppPBGRA;
        let mut pixels = vec![[0; 4]; width as usize * height as usize];
        unsafe {
            // Before the scaling, because colours of a palette cannot be mixed.
            let picture = WICConvertBitmapSource(format, picture)?;
            let mut own = (0, 0);
            picture.GetSize(&mut own.0, &mut own.1)?;
            let scaled = covering(own, (width, height));

            let scaler = self.factory.CreateBitmapScaler()?;
            scaler.Initialize(&picture, scaled.0, scaled.1, WICBitmapInterpolationModeFant)?;
            let part = WICRect {
                X: ((scaled.0 - width) / 2) as i32,
                Y: ((scaled.1 - height) / 2) as i32,
                Width: width as i32,
                Height: height as i32,
            };
            // The scaler may choose another format.
            WICConvertBitmapSource(format, &scaler)?.CopyPixels(
                &part,
                width * size_of::<[u8; 4]>() as u32,
                pixels.as_flattened_mut(),
            )?;
        }
        Ok(Picture {
            width: width as usize,
            height: height as usize,
            pixels,
        })
    }
}

/// The files that may give the picture, the best first.
fn sources(game: &Game) -> Vec<Source> {
    let covers = [&game.wide_cover, &game.square_cover];
    let covers = covers.into_iter().flatten().filter_map(|p| source(p, None));
    covers.chain(source(&game.exe, Some(0))).collect()
}

fn source(path: &Path, icon: Option<i32>) -> Option<Source> {
    let data = fs::metadata(path).ok()?;
    Some(Source {
        path: path.to_owned(),
        size: data.len(),
        time: data.modified().ok(),
        icon,
    })
}

/// The icon that Windows gives to programs without one.
fn program_icon() -> Option<Source> {
    let mut info = SHSTOCKICONINFO {
        cbSize: size_of::<SHSTOCKICONINFO>() as u32,
        ..Default::default()
    };
    unsafe { SHGetStockIconInfo(SIID_APPLICATION, SHGSI_ICONLOCATION, &mut info) }.ok()?;
    // SAFETY: Windows has written a text with a zero at its end.
    let file = unsafe { PCWSTR(info.szPath.as_ptr()).to_hstring() };
    source(Path::new(&file.to_os_string()), Some(info.iIcon))
}

/// The smallest size with the shape of `own` that covers `area`.
fn covering(own: (u32, u32), area: (u32, u32)) -> (u32, u32) {
    let [own_width, own_height] = [own.0, own.1].map(|length| u64::from(length.max(1)));
    let (width, height) = (u64::from(area.0), u64::from(area.1));
    // A picture that is one pixel high would become millions wide.
    let most = |length: u64, area: u64| length.min(area * 100) as u32;
    if own_width * height >= own_height * width {
        let scaled = (own_width * height).div_ceil(own_height);
        (most(scaled, width), area.1)
    } else {
        let scaled = (own_height * width).div_ceil(own_width);
        (area.0, most(scaled, height))
    }
}

/// `icon` has premultiplied alpha.
fn in_the_middle(icon: &Picture, width: usize, height: usize) -> Picture {
    let [b, g, r] = BACKGROUND;
    let mut pixels = vec![[b, g, r, 255]; width * height];
    let (left, top) = ((width - icon.width) / 2, (height - icon.height) / 2);
    for (y, row) in icon.pixels.chunks_exact(icon.width).enumerate() {
        let start = (top + y) * width + left;
        for (to, from) in pixels[start..].iter_mut().zip(row) {
            for (to, from_colour) in to.iter_mut().zip(&from[..3]) {
                let behind = u32::from(*to) * u32::from(255 - from[3]) / 255;
                *to = from_colour.saturating_add(behind as u8);
            }
        }
    }
    Picture {
        width,
        height,
        pixels,
    }
}

fn encoded(picture: &Picture) -> EncodedImage {
    EncodedImage::new(picture.bmp())
}

#[cfg(test)]
mod tests {
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

    use super::*;

    #[test]
    fn covers_the_whole_area() {
        let area = (64, 36);
        assert_eq!(covering((640, 360), area), area);
        assert_eq!(covering((100, 100), area), (64, 64));
        assert_eq!(covering((1000, 50), area), (720, 36));
        assert_eq!(covering((3, 1), area), (108, 36));
        assert_eq!(covering((0, 0), area), (64, 64));
        assert_eq!(covering((u32::MAX, 1), area), (6400, 36));
        assert_eq!(covering((1, u32::MAX), area), (64, 3600));
    }

    #[test]
    fn an_icon_lies_on_a_plain_colour() {
        let icon = Picture {
            width: 2,
            height: 1,
            pixels: vec![[1, 2, 3, 255], [0; 4]],
        };
        let picture = in_the_middle(&icon, 4, 3);
        let [b, g, r] = BACKGROUND;
        let mut expected = [[b, g, r, 255]; 12];
        expected[5] = [1, 2, 3, 255];
        assert_eq!(picture.pixels, expected);
    }

    #[test]
    fn a_picture_for_every_game() {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.unwrap();
        let folder = std::env::temp_dir().join(format!("oxivr-app-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        // Two pixels side by side, red and black.
        let cover = folder.join("cover.bmp");
        let mut bmp =
            b"BM\x3e\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0\x02\0\0\0\x01\0\0\0\x01\0\x18\0".to_vec();
        bmp.resize(54, 0);
        bmp.extend([0, 0, 255, 0, 0, 0, 0, 0]);
        fs::write(&cover, &bmp).unwrap();
        let broken = folder.join("broken.png");
        fs::write(&broken, "no picture").unwrap();

        let mut pictures = Pictures::new().unwrap();
        let frame = pictures.frame(&cover).unwrap();
        let red = pictures.filled(&frame, (2, 1)).unwrap();
        assert_eq!(red.pixels, [[0, 0, 255, 255], [0, 0, 0, 255]]);
        // It keeps the file open, and the folder goes at the end.
        drop(frame);

        let game = |wide: Option<&PathBuf>, state| Game {
            key: String::new(),
            name: String::new(),
            found_name: String::new(),
            state,
            exe: PathBuf::new(),
            arguments: String::new(),
            folder: PathBuf::new(),
            library: None,
            wide_cover: wide.cloned(),
            square_cover: None,
        };
        let sharp = pictures.cover(&game(Some(&cover), State::Ready)).unwrap();
        assert_eq!(sharp.as_bytes(), bmp, "the file itself");
        let again = pictures.cover(&game(Some(&cover), State::Ready)).unwrap();
        assert_eq!(sharp.as_bytes().as_ptr(), again.as_bytes().as_ptr());

        let grey = pictures.cover(&game(Some(&cover), State::Away)).unwrap();
        assert_eq!(grey.as_bytes().len(), 54 + 4 * 640 * 360);
        assert!(
            grey.as_bytes()[54..]
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| p[0] == p[2])
        );

        // Neither a cover nor an exe, so both get the icon of Windows.
        let icon = pictures.cover(&game(None, State::Ready)).unwrap();
        assert_eq!(
            pictures.cover(&game(Some(&broken), State::Ready)),
            Some(icon.clone())
        );
        let plain = [BACKGROUND[0], BACKGROUND[1], BACKGROUND[2], 255];
        let pixels = icon.as_bytes()[54..].as_chunks::<4>().0;
        assert_eq!(pixels[0], plain);
        assert!(pixels.iter().any(|&pixel| pixel != plain));

        let backdrops = pictures
            .backdrops(&game(Some(&cover), State::Ready))
            .unwrap();
        for (i, one) in backdrops.iter().enumerate() {
            assert_eq!(one.as_bytes().len(), 54 + 4 * 320 * 180);
            assert!(backdrops[..i].iter().all(|other| other != one), "{i}");
        }
        fs::remove_dir_all(&folder).unwrap();
    }
}
