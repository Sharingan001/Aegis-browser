/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Aegis patch 60: WebRender reads pictures where the page has put them. Upstream copies each one
//! on the thread that draws the window: 3 ms for a picture of a film, and more than 100 ms for
//! an animation with all its pictures. The page stood still for so long.

use std::sync::Arc;

use log::warn;
use paint_api::WebRenderExternalImageHandlers;
use parking_lot::Mutex;
use rustc_hash::FxHashMap;
use servo_base::generic_channel::GenericSharedMemory;
use webrender::Transaction;
use webrender_api::{
    Checkpoint, ExternalImage, ExternalImageData, ExternalImageHandler, ExternalImageId,
    ExternalImageSource, ExternalImageType, ImageData, ImageDescriptor, ImageFormat, ImageKey,
    NotificationHandler, NotificationRequest,
};
use webrender_api::units::TexelRect;

/// Smaller ones are copied, which takes no time.
const SMALL: usize = 64 << 10;
/// The numbers of our pictures start here. Those of canvases count from 1.
const OURS: u64 = 1 << 63;

type Memory = Arc<GenericSharedMemory>;

#[derive(Default)]
struct Kept {
    last: u64,
    numbers: FxHashMap<ImageKey, ExternalImageId>,
    pictures: FxHashMap<ExternalImageId, Memory>,
}

#[derive(Clone, Default)]
pub(crate) struct SharedPictures(Arc<Mutex<Kept>>);

/// The renderer has read a picture for the last time.
struct Leaves(SharedPictures, ExternalImageId);

impl NotificationHandler for Leaves {
    fn notify(&self, _: Checkpoint) {
        self.0.0.lock().pictures.remove(&self.1);
    }
}

/// Aegis patch 88: whether WebRender has a surface for pictures of this form. Otherwise it would end
/// the whole browser. Pages only send such pictures if somebody has taken them over.
pub(crate) fn has_place(descriptor: &ImageDescriptor) -> bool {
    use aegis_pieces::planes::{LARGEST, SHARED};
    let larger = descriptor.size.width.max(descriptor.size.height);
    let has_place = match descriptor.format {
        ImageFormat::R8 | ImageFormat::RGBA8 | ImageFormat::BGRA8 => true,
        // The tints of a film. Small ones would share a surface, and large ones are cut into small.
        ImageFormat::RG8 => larger > SHARED as i32 && larger <= LARGEST as i32,
        _ => false,
    };
    if !has_place {
        warn!("There is no place for {descriptor:?}");
    }
    has_place
}

impl SharedPictures {
    /// What WebRender gets for the picture `key`. `None` if there are fewer pixels than the page
    /// says.
    pub(crate) fn keep(
        &self,
        transaction: &mut Transaction,
        key: ImageKey,
        descriptor: &ImageDescriptor,
        memory: GenericSharedMemory,
        animated: bool,
    ) -> Option<ImageData> {
        let size = descriptor.size;
        let row = descriptor.compute_stride() as usize;
        let needed = usize::try_from(descriptor.offset)
            .ok()?
            .checked_add(row.checked_mul(usize::try_from(size.height).ok()?)?)?;
        if !has_place(descriptor) {
            return None;
        }
        if memory.len() < needed {
            warn!("A picture of {size:?} has only {} bytes", memory.len());
            return None;
        }
        self.forget(transaction, key);
        if memory.len() < SMALL && !animated {
            return Some(ImageData::Raw(memory.into_arc_vec()));
        }
        let mut kept = self.0.lock();
        kept.last += 1;
        let id = ExternalImageId(OURS | kept.last);
        kept.numbers.insert(key, id);
        kept.pictures.insert(id, Arc::new(memory));
        Some(reads(id))
    }

    /// The same picture again, of which another part is shown now.
    pub(crate) fn again(&self, key: ImageKey, descriptor: &ImageDescriptor) -> Option<ImageData> {
        if !has_place(descriptor) {
            return None;
        }
        let kept = self.0.lock();
        let id = kept.numbers.get(&key)?;
        let needed = usize::try_from(descriptor.offset).ok()? +
            descriptor.compute_stride() as usize * usize::try_from(descriptor.size.height).ok()?;
        (kept.pictures.get(id)?.len() >= needed).then(|| reads(*id))
    }

    /// A picture that was already built may still need it, so it goes after the next one.
    pub(crate) fn forget(&self, transaction: &mut Transaction, key: ImageKey) {
        if let Some(id) = self.0.lock().numbers.remove(&key) {
            transaction.notify(NotificationRequest::new(
                Checkpoint::FrameTexturesUpdated,
                Box::new(Leaves(self.clone(), id)),
            ));
        }
    }
}

fn reads(id: ExternalImageId) -> ImageData {
    ImageData::External(ExternalImageData {
        id,
        channel_index: 0,
        image_type: ExternalImageType::Buffer,
        normalized_uvs: false,
    })
}

/// Gives WebRender our pictures, and those of canvases as before.
pub(crate) struct Handlers {
    pub(crate) others: Box<WebRenderExternalImageHandlers>,
    pub(crate) ours: SharedPictures,
    /// WebRender reads these now.
    pub(crate) locked: FxHashMap<ExternalImageId, Memory>,
}

impl ExternalImageHandler for Handlers {
    fn lock(
        &mut self,
        key: ExternalImageId,
        channel_index: u8,
        is_composited: bool,
    ) -> ExternalImage<'_> {
        if key.0 & OURS == 0 {
            return self.others.lock(key, channel_index, is_composited);
        }
        let memory = self.ours.0.lock().pictures.get(&key).cloned();
        let source = match memory {
            Some(memory) => {
                let memory: &[u8] = self.locked.entry(key).insert_entry(memory).into_mut();
                ExternalImageSource::RawData(memory)
            },
            None => {
                warn!("A picture left too early");
                ExternalImageSource::Invalid
            },
        };
        ExternalImage {
            uv: TexelRect::new(0.0, 0.0, 1.0, 1.0),
            source,
        }
    }

    fn unlock(&mut self, key: ExternalImageId, channel_index: u8) {
        if key.0 & OURS == 0 {
            return self.others.unlock(key, channel_index);
        }
        self.locked.remove(&key);
    }
}

#[cfg(test)]
mod tests {
    use webrender_api::ImageDescriptorFlags;

    use super::*;

    /// Each of the others ends the painter, and with it the browser.
    #[test]
    fn only_pictures_with_a_place_are_accepted() {
        let fits = |width, height, format| {
            let flags = ImageDescriptorFlags::empty();
            has_place(&ImageDescriptor::new(width, height, format, flags))
        };
        assert!(fits(1, 1, ImageFormat::BGRA8) && fits(9000, 9000, ImageFormat::RGBA8));
        assert!(fits(960, 540, ImageFormat::RG8) && fits(300, 513, ImageFormat::RG8));
        for (width, height) in [(1, 1), (512, 512), (4097, 540), (540, 9000)] {
            assert!(!fits(width, height, ImageFormat::RG8), "{width} x {height}");
        }
        for format in [ImageFormat::RG16, ImageFormat::RGBAF32, ImageFormat::RGBAI32, ImageFormat::R16] {
            assert!(!fits(960, 540, format), "{format:?}");
        }
    }
}
