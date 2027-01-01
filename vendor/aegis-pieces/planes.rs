//! Pictures of films as the decoder gives them: how bright each point is, then a color for each four
//! points (NV12). The graphics card makes red, green and blue of it while it draws. Before, the
//! processor did that, and each picture was two and a half times as large on its way (D-094).

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, OnceLock};

/// How red, green and blue were turned into light and tints.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Matrix {
    Bt601,
    Bt709,
    Bt2020,
}

/// Whether black is 0 and white 255, or 16 and 235 as in most films.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Meaning {
    pub matrix: Matrix,
    pub full: bool,
}

/// One picture, cut into its two parts.
pub struct Planes<'a> {
    pub lights: &'a [u8],
    pub tints: &'a [u8],
    pub meaning: Meaning,
}

/// What stands after the points, so that whoever gets a picture can tell it from one in red, green
/// and blue: that one has four bytes for each point.
const END: usize = 2;
/// WebRender puts small pictures together on one surface, and has none for tints: it would end the
/// browser. So the tints of a picture have to be larger than this. Small films are easy anyway.
pub const SHARED: u32 = 512;
/// It cuts larger ones into tiles, which pictures in two parts cannot have.
pub const LARGEST: u32 = 4096;

fn sizes(width: u32, height: u32) -> (usize, usize) {
    let (width, height) = (width as usize, height as usize);
    (
        width * height,
        width.div_ceil(2) * height.div_ceil(2) * 2,
    )
}

/// How many bytes a picture of this size has. `None` if it has to be in red, green and blue.
pub fn size(width: u32, height: u32) -> Option<usize> {
    let (lights, tints) = sizes(width, height);
    // In rows of an odd length, light and tints would not have the same one.
    let larger = width.max(height);
    let fits = larger.div_ceil(2) > SHARED && larger <= LARGEST && width % 2 == 0;
    fits.then_some(lights + tints + END)
}

/// Writes the end of a picture.
pub fn seal(data: &mut [u8], meaning: Meaning) {
    if let Some(end) = data.last_chunk_mut::<END>() {
        *end = [meaning.matrix as u8, u8::from(meaning.full)];
    }
}

/// `None` if this is a picture in red, green and blue.
pub fn split(data: &[u8], width: u32, height: u32) -> Option<Planes<'_>> {
    if data.len() != size(width, height)? {
        return None;
    }
    let (lights, rest) = data.split_at(sizes(width, height).0);
    let (tints, end) = rest.split_last_chunk::<END>()?;
    let matrix = match end[0] {
        0 => Matrix::Bt601,
        1 => Matrix::Bt709,
        _ => Matrix::Bt2020,
    };
    Some(Planes {
        lights,
        tints,
        meaning: Meaning {
            matrix,
            full: end[1] != 0,
        },
    })
}

/// Makes blue, green, red and a full last byte of it, for scripts that draw with a film. The player
/// puts it here.
pub static IN_COLORS: OnceLock<fn(&[u8], u32, u32) -> Option<Vec<u8>>> = OnceLock::new();

/// A name of a picture in the painter.
pub type Key = (u32, u32);

/// The painter knows each of the two parts under a name of its own, but the page shows a film under
/// one. So layout looks here for the other one.
static PARTNERS: LazyLock<Mutex<HashMap<Key, (Key, Meaning)>>> = LazyLock::new(Mutex::default);

pub fn join(lights: Key, tints: Key, meaning: Meaning) {
    PARTNERS.lock().unwrap().insert(lights, (tints, meaning));
}

pub fn partner(lights: Key) -> Option<(Key, Meaning)> {
    PARTNERS.lock().unwrap().get(&lights).copied()
}

/// Returns the name of the other part, which has to go too.
pub fn forget(lights: Key) -> Option<Key> {
    Some(PARTNERS.lock().unwrap().remove(&lights)?.0)
}
