//! Pictures in memory: the blurred and grey versions of a cover.

/// Rows from the top, each pixel blue, green, red, alpha.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    /// `width * height` of them.
    pub pixels: Vec<[u8; 4]>,
}

impl Picture {
    /// Three box blurs, which are close to a Gaussian one. The edges go on outside of the picture.
    pub fn blurred(&self, radius: usize) -> Self {
        let mut picture = self.clone();
        for _ in 0..3 {
            picture = picture.blurred_rows(radius).blurred_rows(radius);
        }
        picture
    }

    /// Blurs each row and writes it as a column, so that two passes do both directions.
    fn blurred_rows(&self, radius: usize) -> Self {
        let (width, height) = (self.width, self.height);
        let mut pixels = vec![[0; 4]; self.pixels.len()];
        let count = 2 * radius as u32 + 1;
        for (y, row) in self.pixels.chunks_exact(width.max(1)).enumerate() {
            // `i` is moved by `radius`, because the first ones lie before the row.
            let at = |i: usize| row[i.saturating_sub(radius).min(width - 1)].map(u32::from);
            let mut sum = [0; 4];
            for i in 0..=2 * radius {
                let new = at(i);
                sum = std::array::from_fn(|c| sum[c] + new[c]);
            }
            for x in 0..width {
                pixels[x * height + y] = sum.map(|sum| ((sum + count / 2) / count) as u8);
                let (new, old) = (at(x + 2 * radius + 1), at(x));
                sum = std::array::from_fn(|c| sum[c] + new[c] - old[c]);
            }
        }
        Self {
            width: height,
            height: width,
            pixels,
        }
    }

    /// `brightness` and `colour` are the parts that stay, from 0 to 1. Without colour it is grey.
    pub fn grey(&self, brightness: f32, colour: f32) -> Self {
        let pixels = self.pixels.iter().map(|&[b, g, r, a]| {
            let [b, g, r] = [b, g, r].map(f32::from);
            let grey = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            let mix = |c: f32| ((grey + (c - grey) * colour) * brightness).round() as u8;
            [mix(b), mix(g), mix(r), a]
        });
        Self {
            pixels: pixels.collect(),
            ..*self
        }
    }

    /// A BMP file with 32 bits for each pixel, all opaque.
    pub fn bmp(&self) -> Vec<u8> {
        const HEADERS: u32 = 54;
        let size = HEADERS + 4 * self.pixels.len() as u32;
        let (width, height) = (self.width as u32, self.height as u32);
        let mut file = b"BM".to_vec();
        // The size, nothing, the place of the pixels, the size of the second header, the size of the
        // picture, and one plane with 32 bits.
        for number in [size, 0, HEADERS, 40, width, height, 1 | 32 << 16] {
            file.extend(number.to_le_bytes());
        }
        file.resize(HEADERS as usize, 0);
        // The lowest row comes first.
        for row in self.pixels.chunks(self.width.max(1)).rev() {
            file.extend(row.iter().flat_map(|&[b, g, r, _]| [b, g, r, 255]));
        }
        file
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(width: usize, height: usize, pixel: impl Fn(usize, usize) -> [u8; 4]) -> Picture {
        let pixels = (0..width * height).map(|i| pixel(i % width, i / width));
        Picture {
            width,
            height,
            pixels: pixels.collect(),
        }
    }

    #[test]
    fn blur_keeps_plain_areas_and_the_size() {
        for (width, height) in [(1, 1), (5, 3), (3, 40)] {
            let plain = picture(width, height, |_, _| [10, 200, 255, 255]);
            for radius in [0, 1, 7] {
                assert_eq!(plain.blurred(radius), plain, "{width}x{height}, {radius}");
            }
        }
        let empty = picture(0, 0, |_, _| [0; 4]);
        assert_eq!(empty.blurred(3), empty);
    }

    #[test]
    fn blur_spreads_a_point_evenly() {
        let (width, height) = (31, 21);
        let point = picture(width, height, |x, y| {
            [if (x, y) == (15, 10) { 255 } else { 0 }; 4]
        });
        assert_eq!(point.blurred(0), point);
        let blurred = point.blurred(1);
        let at = |x: usize, y: usize| blurred.pixels[y * width + x][0];
        // The middle of three boxes of three is 7/27, in both directions.
        assert!((16..=18).contains(&at(15, 10)), "{}", at(15, 10));
        assert!(at(15, 10) > at(16, 10) && at(16, 10) > at(17, 10) && at(17, 10) > 0);
        for (x, y) in [(1, 0), (2, 1), (3, 3)] {
            assert_eq!(at(15 + x, 10 + y), at(15 - x, 10 - y));
            assert_eq!(at(15 + x, 10 + y), at(15 - x, 10 + y));
        }
        assert_eq!(at(15 + 4, 10), 0);
        assert_eq!(at(0, 0), 0);
    }

    #[test]
    fn blur_repeats_the_edge() {
        // Black outside of the picture would darken the left side.
        let halves = picture(20, 2, |x, _| [if x < 10 { 200 } else { 0 }; 4]);
        let blurred = halves.blurred(2);
        assert_eq!(blurred.pixels[0], [200; 4]);
        assert_eq!(blurred.pixels[19], [0; 4]);
    }

    #[test]
    fn grey_versions() {
        let red = picture(1, 1, |_, _| [0, 0, 255, 7]);
        assert_eq!(red.grey(1.0, 1.0), red);
        assert_eq!(red.grey(1.0, 0.0).pixels, [[54, 54, 54, 7]]);
        assert_eq!(red.grey(0.5, 0.0).pixels, [[27, 27, 27, 7]]);
        assert_eq!(red.grey(0.6, 0.3).pixels, [[23, 23, 69, 7]]);
    }

    #[test]
    fn bmp_file() {
        let file = picture(3, 2, |x, y| [x as u8, y as u8, 9, 0]).bmp();
        assert_eq!(file.len(), 54 + 24);
        assert_eq!(&file[..2], b"BM");
        let number = |at: usize| u32::from_le_bytes(file[at..at + 4].try_into().unwrap());
        assert_eq!([2, 10, 14, 18, 22].map(number), [78, 54, 40, 3, 2]);
        assert_eq!(file[26..30], [1, 0, 32, 0]);
        assert_eq!(file[54..58], [0, 1, 9, 255], "the lowest row is first");
        assert_eq!(file[74..78], [2, 0, 9, 255]);
    }
}
