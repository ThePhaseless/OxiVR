//! The pictures of the games: a cover, or else the icon of the program.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use oxivr_core::abi::LOG_ERROR;
use oxivr_core::log::write_file;
use oxivr_library::games::Game;
use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateDIBSection, DIB_RGB_COLORS,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICBitmapSource, IWICImagingFactory,
    WICBitmapInterpolationModeFant, WICConvertBitmapSource, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Controls::{HIMAGELIST, ILC_COLOR32, ImageList_Add, ImageList_Create};
use windows::Win32::UI::Shell::{
    SHDefExtractIconW, SHGSI_ICONLOCATION, SHGetStockIconInfo, SHSTOCKICONINFO, SIID_APPLICATION,
};
use windows::Win32::UI::WindowsAndMessaging::HICON;
use windows::core::{Error, HSTRING, Owned, PCWSTR, Param, Result as WinResult};

const BYTES_PER_PIXEL: usize = 4;

/// The pixels of one square picture, from the top left, with premultiplied alpha.
type Pixels = Vec<u8>;

/// A file that may give the picture.
#[derive(Clone, PartialEq)]
struct Source {
    path: PathBuf,
    size: u64,
    time: Option<SystemTime>,
    is_program: bool,
}

pub struct Pictures {
    factory: IWICImagingFactory,
    /// The side of a picture in pixels.
    side: u32,
    /// By path. `None` when the file gives no picture.
    made: HashMap<PathBuf, (Source, Option<Pixels>)>,
    /// What the last list was made from.
    last: Option<Vec<Vec<Source>>>,
}

impl Pictures {
    /// The thread must have started COM.
    pub fn new(side: u32) -> WinResult<Self> {
        Ok(Self {
            factory: unsafe {
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
            }?,
            side,
            made: HashMap::new(),
            last: None,
        })
    }

    pub fn set_side(&mut self, side: u32) {
        if side != self.side {
            self.side = side;
            self.made.clear();
            self.last = None;
        }
    }

    /// One picture for each game, in this order. `None` when nothing changed since the last call.
    pub fn list(&mut self, games: &[Game]) -> Option<Owned<HIMAGELIST>> {
        let sources: Vec<Vec<Source>> = games.iter().map(sources).collect();
        if self.last.as_ref() == Some(&sources) {
            return None;
        }
        let program = self.program_icon().unwrap_or_else(|_| self.empty());
        let side = self.side as i32;
        // SAFETY: the new list belongs only to us.
        let list = unsafe {
            Owned::new(ImageList_Create(
                side,
                side,
                ILC_COLOR32,
                games.len() as i32,
                0,
            ))
        };
        for game in &sources {
            let made = game.iter().find_map(|source| self.pixels(source));
            if let Err(e) = add(*list, self.side, &made.unwrap_or_else(|| program.clone())) {
                // The next pass tries again.
                write_file(LOG_ERROR, &format!("cannot make the pictures: {e}"));
                return None;
            }
        }
        self.last = Some(sources);
        Some(list)
    }

    fn pixels(&mut self, source: &Source) -> Option<Pixels> {
        if let Some((old, pixels)) = self.made.get(&source.path)
            && old == source
        {
            return pixels.clone();
        }
        let file = HSTRING::from(source.path.as_path());
        let pixels = match source.is_program {
            true => self.icon(&file, 0),
            false => self.cover(&file),
        }
        .ok();
        let entry = (source.clone(), pixels.clone());
        self.made.insert(source.path.clone(), entry);
        pixels
    }

    fn cover(&self, file: &HSTRING) -> WinResult<Pixels> {
        let frame = unsafe {
            self.factory
                .CreateDecoderFromFilename(
                    file,
                    None,
                    GENERIC_READ,
                    WICDecodeMetadataCacheOnDemand,
                )?
                .GetFrame(0)?
        };
        self.fit(&frame)
    }

    fn icon(&self, file: &HSTRING, index: i32) -> WinResult<Pixels> {
        let mut icon = HICON::default();
        unsafe { SHDefExtractIconW(file, index, 0, Some(&mut icon), None, self.side) }.ok()?;
        // Not an error of Windows, but a file without icons.
        if icon.is_invalid() {
            return Err(Error::empty());
        }
        // SAFETY: the new icon belongs only to us.
        let icon = unsafe { Owned::new(icon) };
        self.fit(&unsafe { self.factory.CreateBitmapFromHICON(*icon) }?)
    }

    /// The icon that Windows gives to programs without one.
    fn program_icon(&self) -> WinResult<Pixels> {
        let mut info = SHSTOCKICONINFO {
            cbSize: size_of::<SHSTOCKICONINFO>() as u32,
            ..Default::default()
        };
        unsafe { SHGetStockIconInfo(SIID_APPLICATION, SHGSI_ICONLOCATION, &mut info) }?;
        // SAFETY: Windows has written a text with a zero at its end.
        let file = unsafe { PCWSTR(info.szPath.as_ptr()).to_hstring() };
        self.icon(&file, info.iIcon)
    }

    fn empty(&self) -> Pixels {
        vec![0; self.side as usize * self.side as usize * BYTES_PER_PIXEL]
    }

    /// Scales the picture into the middle of the square. What it does not cover stays transparent.
    fn fit(&self, picture: impl Param<IWICBitmapSource>) -> WinResult<Pixels> {
        let format = &GUID_WICPixelFormat32bppPBGRA;
        let mut pixels = self.empty();
        unsafe {
            // Before the scaling, because colours of a palette cannot be mixed.
            let picture = WICConvertBitmapSource(format, picture)?;
            let (mut width, mut height) = (0, 0);
            picture.GetSize(&mut width, &mut height)?;
            let (width, height) = fitted(width, height, self.side);

            let scaler = self.factory.CreateBitmapScaler()?;
            scaler.Initialize(&picture, width, height, WICBitmapInterpolationModeFant)?;
            // The scaler may choose another format.
            let scaled = WICConvertBitmapSource(format, &scaler)?;

            let line = self.side as usize * BYTES_PER_PIXEL;
            let left = ((self.side - width) / 2) as usize * BYTES_PER_PIXEL;
            let top = ((self.side - height) / 2) as usize * line;
            scaled.CopyPixels(std::ptr::null(), line as u32, &mut pixels[top + left..])?;
        }
        Ok(pixels)
    }
}

/// The files that may give the picture, the best first.
fn sources(game: &Game) -> Vec<Source> {
    let source = |path: &Path, is_program| {
        let data = fs::metadata(path).ok()?;
        Some(Source {
            path: path.to_owned(),
            size: data.len(),
            time: data.modified().ok(),
            is_program,
        })
    };
    let covers = [&game.square_cover, &game.wide_cover];
    let covers = covers
        .into_iter()
        .flatten()
        .filter_map(|p| source(p, false));
    covers.chain(source(&game.exe, true)).collect()
}

/// The size of the picture when its longer side fills the square.
fn fitted(width: u32, height: u32, side: u32) -> (u32, u32) {
    let longer = u64::from(width.max(height).max(1));
    let fit = |length: u32| {
        let length = u64::from(length) * u64::from(side) / longer;
        (length as u32).max(1)
    };
    (fit(width), fit(height))
}

fn add(list: HIMAGELIST, side: u32, pixels: &[u8]) -> WinResult<()> {
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: side as i32,
            // Negative: the first line is the top one.
            biHeight: -(side as i32),
            biPlanes: 1,
            biBitCount: 8 * BYTES_PER_PIXEL as u16,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits = std::ptr::null_mut();
    // SAFETY: the new bitmap belongs only to us and has room for exactly these pixels.
    let index = unsafe {
        let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
        let bitmap = Owned::new(bitmap);
        assert_eq!(pixels.len(), (side * side) as usize * BYTES_PER_PIXEL);
        std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast(), pixels.len());
        ImageList_Add(list, *bitmap, None)
    };
    match index {
        -1 => Err(Error::from_thread()),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
    use windows::Win32::UI::Controls::ImageList_GetImageCount;

    use super::*;

    #[test]
    fn keeps_the_shape() {
        assert_eq!(fitted(100, 100, 64), (64, 64));
        assert_eq!(fitted(1000, 500, 64), (64, 32));
        assert_eq!(fitted(10, 32, 64), (20, 64));
        assert_eq!(fitted(100_000, 1, 64), (64, 1));
        assert_eq!(fitted(0, 0, 64), (1, 1));
        assert_eq!(fitted(u32::MAX, u32::MAX, 256), (256, 256));
    }

    #[test]
    fn a_picture_for_every_game() {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.unwrap();
        let folder = std::env::temp_dir().join(format!("oxivr-app-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        // Two red pixels side by side.
        let cover = folder.join("cover.bmp");
        let mut bmp =
            b"BM\x3e\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0\x02\0\0\0\x01\0\0\0\x01\0\x18\0".to_vec();
        bmp.resize(54, 0);
        bmp.extend([0, 0, 255, 0, 0, 255, 0, 0]);
        fs::write(&cover, bmp).unwrap();
        let broken = folder.join("broken.png");
        fs::write(&broken, "no picture").unwrap();

        let mut pictures = Pictures::new(4).unwrap();
        let red = pictures.cover(&HSTRING::from(cover.as_path())).unwrap();
        let clear = [0; 16];
        assert_eq!(red[..16], clear);
        assert_eq!(red[16..48], [0, 0, 255, 255].repeat(8));
        assert_eq!(red[48..], clear);
        assert!(pictures.program_icon().unwrap().iter().any(|&b| b != 0));

        let game = |square: Option<&PathBuf>| Game {
            key: String::new(),
            name: String::new(),
            found_name: String::new(),
            state: oxivr_library::games::State::Ready,
            exe: PathBuf::new(),
            arguments: String::new(),
            folder: PathBuf::new(),
            library: None,
            wide_cover: None,
            square_cover: square.cloned(),
        };
        let games = [game(Some(&cover)), game(Some(&broken)), game(None)];
        let list = pictures.list(&games).unwrap();
        assert_eq!(unsafe { ImageList_GetImageCount(*list) }, 3);
        assert!(pictures.list(&games).is_none(), "nothing changed");
        pictures.set_side(8);
        assert!(pictures.list(&games).is_some());
        fs::remove_dir_all(&folder).unwrap();
    }
}
