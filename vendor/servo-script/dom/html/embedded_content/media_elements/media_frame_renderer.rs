/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::sync::{Arc, Mutex, RwLock, Weak};

use aegis_pieces::planes::{self, Meaning};
use euclid::default::Size2D;
use layout_api::MediaFrame;
use media::{GLPlayerMsg, GLPlayerMsgForward, WindowGLContext};
use paint_api::{CrossProcessPaintApi, ImageUpdate, SerializableImageData};
use pixels::RasterImage;
use servo_base::Epoch;
use servo_base::generic_channel::{GenericCallback, GenericSharedMemory};
use servo_base::id::WebViewId;
use servo_media::player::video::{VideoFrame, VideoFrameRenderer};
use webrender_api::{
    ExternalImageData, ExternalImageId, ExternalImageType, IdNamespace, ImageBufferKind,
    ImageDescriptor, ImageDescriptorFlags, ImageFormat, ImageKey,
};

use crate::tasks::task_source::SendableTaskSource;

#[derive(MallocSizeOf, PartialEq)]
enum FrameStatus {
    Locked,
    Unlocked,
}

#[derive(MallocSizeOf)]
pub(crate) struct FrameHolder(FrameStatus, VideoFrame);

impl FrameHolder {
    fn new(frame: VideoFrame) -> FrameHolder {
        FrameHolder(FrameStatus::Unlocked, frame)
    }

    fn lock(&mut self) {
        if self.0 == FrameStatus::Unlocked {
            self.0 = FrameStatus::Locked;
        };
    }

    fn unlock(&mut self) {
        if self.0 == FrameStatus::Locked {
            self.0 = FrameStatus::Unlocked;
        };
    }

    fn set(&mut self, new_frame: VideoFrame) {
        if self.0 == FrameStatus::Unlocked {
            self.1 = new_frame
        };
    }

    fn get(&self) -> (u32, Size2D<i32>, usize) {
        if self.0 == FrameStatus::Locked {
            (
                self.1.get_texture_id(),
                Size2D::new(self.1.get_width(), self.1.get_height()),
                0,
            )
        } else {
            unreachable!();
        }
    }

    pub(crate) fn get_frame(&self) -> VideoFrame {
        self.1.clone()
    }
}

/// Aegis patch 88: a picture on its way to the painter.
enum Pixels {
    /// Blue, green, red and alpha.
    Colors(GenericSharedMemory),
    /// How bright each point is, and the colors of each four (`aegis_pieces::planes`).
    Planes {
        lights: GenericSharedMemory,
        tints: GenericSharedMemory,
        meaning: Meaning,
        /// Only if the size is a new one.
        new_tints_key: Option<ImageKey>,
    },
}

fn name_of(key: ImageKey) -> planes::Key {
    (key.0.0, key.1)
}

/// Aegis patch 88: the other part of the picture goes too.
fn delete(updates: &mut smallvec::SmallVec<[ImageUpdate; 1]>, key: ImageKey) {
    updates.push(ImageUpdate::DeleteImage(key));
    if let Some((space, number)) = planes::forget(name_of(key)) {
        let tints = ImageKey::new(IdNamespace(space), number);
        updates.push(ImageUpdate::DeleteImage(tints));
    }
}

/// Aegis patch 77: so many pictures of earlier sizes wait at most until the page shows the new one.
const MOST_OLD: usize = 2;

#[derive(MallocSizeOf)]
pub(crate) struct MediaFrameRenderer {
    webview_id: WebViewId,
    /// Aegis patch 77: counts the players. Only the last one may show something.
    turn: usize,
    player_id: Option<usize>,
    #[conditional_malloc_size_of]
    glplayer_id: Arc<RwLock<Option<u64>>>,
    paint_api: CrossProcessPaintApi,
    player_context: WindowGLContext,
    current_frame: Option<MediaFrame>,
    /// Aegis patch 77: pictures of earlier sizes, of which one can still be on the screen.
    old_frames: Vec<ImageKey>,
    /// Aegis patch 77: how often the page was drawn when it did not show the current one yet.
    drawn_before: Option<Epoch>,
    current_frame_holder: Option<FrameHolder>,
    /// <https://html.spec.whatwg.org/multipage/#poster-frame>
    poster_frame: Option<MediaFrame>,
    /// Aegis patch 21: what the page was last laid out with. While that is the current frame,
    /// new pictures go to the screen without laying out the page again for each.
    shown: Option<ImageKey>,
}

impl MediaFrameRenderer {
    pub(crate) fn new(
        webview_id: WebViewId,
        paint_api: CrossProcessPaintApi,
        player_context: WindowGLContext,
    ) -> Self {
        Self {
            webview_id,
            turn: 0,
            player_id: None,
            glplayer_id: Arc::new(RwLock::new(None)),
            paint_api,
            player_context,
            current_frame: None,
            old_frames: Vec::new(),
            drawn_before: None,
            current_frame_holder: None,
            poster_frame: None,
            shown: None,
        }
    }

    pub(crate) fn set_shown(&mut self, frame: Option<MediaFrame>) {
        self.shown = frame.map(|frame| frame.image_key);
    }

    pub(crate) fn is_shown(&self) -> bool {
        self.shown.is_some() && self.shown == self.current_frame.map(|frame| frame.image_key)
    }

    /// Aegis patch 77: deletes the pictures of earlier sizes once the page was drawn with the
    /// current one. Upstream does it after two pictures, and the film was gone until then. Call it
    /// on the script thread, with how often the page was drawn: layout may have taken the current
    /// one already, but only drawing sends it to the screen.
    pub(crate) fn forget_old_frames(&mut self, drawn: Epoch) {
        if !self.is_shown() {
            self.drawn_before = Some(drawn);
        } else if !self.old_frames.is_empty() && *self.drawn_before.get_or_insert(drawn) != drawn {
            let mut updates = smallvec::smallvec![];
            for key in self.old_frames.drain(..) {
                delete(&mut updates, key);
            }
            self.paint_api
                .update_images(self.webview_id.into(), updates);
        }
    }

    pub(crate) fn current_frame(&self) -> Option<MediaFrame> {
        self.current_frame
    }

    pub(crate) fn poster_frame(&self) -> Option<MediaFrame> {
        self.poster_frame
    }

    pub(crate) fn current_frame_holder(&self) -> Option<&FrameHolder> {
        self.current_frame_holder.as_ref()
    }

    pub(crate) fn setup(
        &mut self,
        player_id: usize,
        task_source: SendableTaskSource,
        weak_video_renderer: Weak<Mutex<MediaFrameRenderer>>,
    ) {
        self.player_id = Some(player_id);
        let glplayer_id = self.glplayer_id.clone();
        let callback = GenericCallback::new(move |message| {
            let message = message.unwrap();
            let weak_video_renderer = weak_video_renderer.clone();

            let glplayer_id = glplayer_id.clone();
            task_source.queue(task!(handle_glplayer_message: move || {
                trace!("GLPlayer message {:?}", message);

                let Some(video_renderer) = weak_video_renderer.upgrade() else {
                    return;
                };

                match message {
                    GLPlayerMsgForward::Lock(sender) => {
                        if let Some(holder) = video_renderer
                            .lock()
                            .unwrap()
                            .current_frame_holder
                            .as_mut() {
                                holder.lock();
                                sender.send(holder.get()).unwrap();
                            };
                    },
                    GLPlayerMsgForward::Unlock() => {
                        if let Some(holder) = video_renderer
                            .lock()
                            .unwrap()
                            .current_frame_holder
                            .as_mut() { holder.unlock() }
                    },
                    GLPlayerMsgForward::PlayerId(id) => {
                        let mut glplayer_id = glplayer_id.write().unwrap();
                        if let Some(already_set_id) = *glplayer_id {
                            error!("Player id already set to {already_set_id} will be replaced with {id}");
                        }
                        *glplayer_id = Some(id);
                    },
                }
            }));
        })
        .expect("Could not create callback");

        if let Some(glplayer_thread_sender) = &self.player_context.glplayer_thread_sender {
            glplayer_thread_sender
                .send(GLPlayerMsg::RegisterPlayer(callback))
                .unwrap();
        }
    }

    pub(crate) fn reset(&mut self) {
        self.player_id = None;
        self.turn += 1;

        if let Some(glplayer_id) = self.glplayer_id.write().unwrap().take() {
            self.player_context
                .send(GLPlayerMsg::UnregisterPlayer(glplayer_id));
        }

        self.current_frame_holder = None;

        let mut updates = smallvec::smallvec![];

        if let Some(current_frame) = self.current_frame.take() {
            delete(&mut updates, current_frame.image_key);
        }

        for old_image_key in self.old_frames.drain(..) {
            delete(&mut updates, old_image_key);
        }
        self.drawn_before = None;

        if !updates.is_empty() {
            self.paint_api
                .update_images(self.webview_id.into(), updates);
        }
    }

    pub(crate) fn set_poster_frame(&mut self, image: Option<Arc<RasterImage>>) {
        self.poster_frame = image.and_then(|image| {
            image.id.map(|image_key| MediaFrame {
                image_key,
                width: image.metadata.width as i32,
                height: image.metadata.height as i32,
            })
        });
    }
}

impl Drop for MediaFrameRenderer {
    fn drop(&mut self) {
        self.reset();
    }
}

impl MediaFrameRenderer {
    /// Whether the player with this number may show such a picture now.
    fn takes(&self, turn: usize, frame: &VideoFrame) -> bool {
        self.turn == turn &&
            self.player_id.is_some() &&
            (!frame.is_gl_texture() || self.glplayer_id.read().unwrap().is_some())
    }

    /// Aegis patch 88: whether the picture takes the place of the one before. `in_planes` is the form
    /// that it has.
    fn fits(&self, frame: &VideoFrame, in_planes: bool) -> bool {
        self.current_frame.is_some_and(|before| {
            (before.width, before.height) == (frame.get_width(), frame.get_height()) &&
                planes::partner(name_of(before.image_key)).is_some() == in_planes
        })
    }

    /// Shows a picture. `pixels` are missing if it is a texture. `new_image_key` is only used for
    /// another size than before.
    fn show(
        &mut self,
        frame: VideoFrame,
        pixels: Option<Pixels>,
        new_image_key: ImageKey,
    ) {
        let (width, height) = (frame.get_width(), frame.get_height());
        let describe = |width, height, format| {
            ImageDescriptor::new(width, height, format, ImageDescriptorFlags::empty())
        };
        let descriptor = match pixels {
            Some(Pixels::Planes { .. }) => describe(width, height, ImageFormat::R8),
            _ => describe(width, height, ImageFormat::BGRA8),
        };
        // Aegis patch 88.
        let of_tints = describe((width + 1) / 2, (height + 1) / 2, ImageFormat::RG8);
        let fits = self.fits(&frame, matches!(pixels, Some(Pixels::Planes { .. })));
        let mut updates = smallvec::smallvec![];

        match self.current_frame {
            Some(current_frame) if fits => {
                let key = current_frame.image_key;
                let mut update = |key, descriptor, pixels| {
                    let pixels = SerializableImageData::Raw(pixels);
                    updates.push(ImageUpdate::UpdateImage(key, descriptor, pixels, None));
                };
                match pixels {
                    Some(Pixels::Colors(pixels)) => update(key, descriptor, pixels),
                    Some(Pixels::Planes { lights, tints, .. }) => {
                        if let Some(((space, number), _)) = planes::partner(name_of(key)) {
                            update(key, descriptor, lights);
                            let key = ImageKey::new(IdNamespace(space), number);
                            update(key, of_tints, tints);
                        }
                    },
                    None => {},
                }
            },
            before => {
                let image_data = match (pixels, *self.glplayer_id.read().unwrap()) {
                    (Some(Pixels::Colors(pixels)), _) => SerializableImageData::Raw(pixels),
                    (
                        Some(Pixels::Planes {
                            lights,
                            tints,
                            meaning,
                            new_tints_key: Some(tints_key),
                        }),
                        _,
                    ) => {
                        planes::join(name_of(new_image_key), name_of(tints_key), meaning);
                        updates.push(ImageUpdate::AddImage(
                            tints_key,
                            of_tints,
                            SerializableImageData::Raw(tints),
                            false,
                        ));
                        SerializableImageData::Raw(lights)
                    },
                    // Another film came in between. Its next picture follows at once.
                    (Some(Pixels::Planes { .. }), _) => return,
                    (None, Some(glplayer_id)) => {
                        let texture_target = if frame.is_external_oes() {
                            ImageBufferKind::TextureExternal
                        } else {
                            ImageBufferKind::Texture2D
                        };

                        SerializableImageData::External(ExternalImageData {
                            id: ExternalImageId(glplayer_id),
                            channel_index: 0,
                            image_type: ExternalImageType::TextureHandle(texture_target),
                            normalized_uvs: false,
                        })
                    },
                    (None, None) => return,
                };

                if let Some(before) = before {
                    // Aegis patch 77: what layout never took cannot be on the screen.
                    if self.shown == Some(before.image_key) {
                        self.old_frames.push(before.image_key);
                    } else {
                        delete(&mut updates, before.image_key);
                    }
                    // A page in the background is not drawn, however often the size changes.
                    if self.old_frames.len() > MOST_OLD {
                        delete(&mut updates, self.old_frames.remove(0));
                    }
                }
                self.drawn_before = None;
                self.current_frame = Some(MediaFrame {
                    image_key: new_image_key,
                    width,
                    height,
                });
                updates.push(ImageUpdate::AddImage(
                    new_image_key,
                    descriptor,
                    image_data,
                    false,
                ));
            },
        }

        self.current_frame_holder
            .get_or_insert_with(|| FrameHolder::new(frame.clone()))
            .set(frame);

        self.paint_api
            .update_images(self.webview_id.into(), updates);
        if self.is_shown() {
            self.paint_api.generate_frame(vec![self.webview_id.into()]);
        }
    }
}

/// Aegis patch 77: what a player gets to show its pictures, one for each player. It waits for the
/// window and copies the picture before it locks the renderer. Upstream did both with the lock, and
/// script and layout stood still for so long.
#[derive(MallocSizeOf)]
pub(crate) struct FrameSender {
    webview_id: WebViewId,
    paint_api: CrossProcessPaintApi,
    #[ignore_malloc_size_of = "Belongs to the element"]
    renderer: Weak<Mutex<MediaFrameRenderer>>,
    turn: usize,
}

impl FrameSender {
    /// For a new player. The one before can show nothing from here on.
    pub(crate) fn new(renderer: &Arc<Mutex<MediaFrameRenderer>>) -> Self {
        let mut locked = renderer.lock().unwrap();
        locked.turn += 1;
        Self {
            webview_id: locked.webview_id,
            paint_api: locked.paint_api.clone(),
            renderer: Arc::downgrade(renderer),
            turn: locked.turn,
        }
    }
}

impl VideoFrameRenderer for FrameSender {
    fn render(&mut self, frame: VideoFrame) {
        let Some(renderer) = self.renderer.upgrade() else {
            return;
        };
        if !renderer.lock().unwrap().takes(self.turn, &frame) {
            return;
        }

        // Aegis patch 21: the answer comes after the picture before this one was taken. Without
        // waiting for it, a slow computer gets more pictures than it can draw, and keeps them
        // all: 15 GB after some seconds in 4K.
        // The key is only a number, so nothing is left over if nobody uses it.
        let Some(new_image_key) = self.paint_api.generate_image_key_blocking(self.webview_id)
        else {
            return;
        };
        let pixels = (!frame.is_gl_texture()).then(|| {
            let data = frame.get_data();
            let size = (frame.get_width() as u32, frame.get_height() as u32);
            let Some(parts) = planes::split(&data, size.0, size.1) else {
                return Pixels::Colors(GenericSharedMemory::from_arc_vec(data));
            };
            let is_new = !renderer.lock().unwrap().fits(&frame, true);
            Pixels::Planes {
                lights: GenericSharedMemory::from_bytes(parts.lights),
                tints: GenericSharedMemory::from_bytes(parts.tints),
                meaning: parts.meaning,
                new_tints_key: is_new
                    .then(|| self.paint_api.generate_image_key_blocking(self.webview_id))
                    .flatten(),
            }
        });

        // The page may have taken another film in the meantime.
        let mut renderer = renderer.lock().unwrap();
        if renderer.takes(self.turn, &frame) {
            renderer.show(frame, pixels, new_image_key);
        }
    }
}
