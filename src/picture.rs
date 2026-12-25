//! The user's picture behind the start page: a smaller copy in the folder of the window.

use std::io::{Cursor, Error};
use std::path::Path;

use image::{ImageFormat, ImageReader, Limits, RgbImage};

pub const FILE: &str = "start.jpg";
/// As large as most screens. Larger ones would only take memory.
const WIDEST: u32 = 2560;
const HIGHEST: u32 = 1600;
const MAX_FILE: u64 = 60_000_000;

/// Reads a picture. One that would need too much memory is refused.
pub fn read(path: &Path) -> Result<RgbImage, Error> {
    if std::fs::metadata(path)?.len() > MAX_FILE {
        return Err(Error::other("it is too large"));
    }
    let mut reader = ImageReader::new(Cursor::new(std::fs::read(path)?)).with_guessed_format()?;
    let mut limits = Limits::default();
    (limits.max_image_width, limits.max_image_height) = (Some(16_000), Some(16_000));
    limits.max_alloc = Some(600_000_000);
    reader.limits(limits);
    let picture = reader.decode().map_err(Error::other)?;
    Ok(if picture.width() > WIDEST || picture.height() > HIGHEST {
        picture.thumbnail(WIDEST, HIGHEST).into_rgb8()
    } else {
        picture.into_rgb8()
    })
}

/// Keeps a smaller copy, which has none of the notes that cameras leave, such as the place.
pub fn copy(from: &Path, to: &Path) -> Result<(), Error> {
    let picture = read(from)?;
    picture
        .save_with_format(to, ImageFormat::Jpeg)
        .map_err(Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_get_smaller_and_other_files_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let (from, to) = (dir.path().join("a.png"), dir.path().join(FILE));
        RgbImage::from_pixel(5_000, 1_000, image::Rgb([200, 10, 0]))
            .save(&from)
            .unwrap();
        copy(&from, &to).unwrap();
        let read = read(&to).unwrap();
        assert_eq!(read.dimensions(), (2560, 512));
        assert!(read.get_pixel(9, 9).0[0] > 180);
        std::fs::write(&from, "<svg>").unwrap();
        assert!(copy(&from, &to).is_err());
        assert!(copy(&dir.path().join("none"), &to).is_err());
    }
}
