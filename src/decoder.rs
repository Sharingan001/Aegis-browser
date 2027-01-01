//! Decodes films that a page hands over in pieces (D-058): single pictures and sound go straight
//! into the decoders of Windows. Runs in the sandbox of the page, like `media`.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::mem::ManuallyDrop;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};

use aegis_pieces::planes::{Matrix, Meaning};
use aegis_pieces::{Codec, Film, Format, Kind, Next, Place, SECOND, Sample};
use windows::Win32::Foundation::{E_ABORT, HMODULE};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_NV12;
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_GPU_PREFERENCE_MINIMUM_POWER, IDXGIAdapter, IDXGIFactory6,
};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::Storage::Packaging::Appx::{
    GetPackagePathByFullName, GetPackagesByPackageFamily,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::System::WinRT::IActivationFactory;
use windows::core::{Error, GUID, HRESULT, HSTRING, Interface, PCWSTR, PWSTR, Ref, Result, s};

use crate::speaker::RATE;

/// What a source answers when it is asked for the next sample.
pub enum Got {
    Sample(Data),
    /// The page has not brought it yet. Files wait themselves.
    Wait,
    End,
}

/// Where the picture is in what the decoder gives.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Picture {
    /// Bytes from one row to the next.
    pub stride: u32,
    pub rows: u32,
    pub left: u32,
    pub top: u32,
    pub width: u32,
    pub height: u32,
    /// Phones store upright films lying down. A quarter turn is 90.
    pub turn: u32,
    pub colors: Colors,
}

/// How to get red, green and blue from brightness and two color differences, times 65536.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colors {
    pub black: i32,
    pub light: i32,
    pub red: i32,
    pub green: [i32; 2],
    pub blue: i32,
}

/// The ways in which films write their colors, in the words of Windows and in ours.
const MATRICES: [(MFVideoTransferMatrix, Matrix); 3] = [
    (MFVideoTransferMatrix_BT601, Matrix::Bt601),
    (MFVideoTransferMatrix_BT709, Matrix::Bt709),
    (MFVideoTransferMatrix_BT2020_10, Matrix::Bt2020),
];

impl Colors {
    /// The same for the graphics card, if it knows these.
    pub fn meaning(&self) -> Option<Meaning> {
        let all = MATRICES.iter().map(|(_, matrix)| *matrix);
        let all = all.flat_map(|matrix| [false, true].map(|full| Meaning { matrix, full }));
        all.into_iter().find(|meaning| *self == Self::of(*meaning))
    }

    pub fn of(meaning: Meaning) -> Self {
        let name = MATRICES.iter().find(|(_, own)| *own == meaning.matrix);
        let range = if meaning.full {
            MFNominalRange_0_255
        } else {
            MFNominalRange_16_235
        };
        Self::new(name.map(|(name, _)| name.0 as u32), Some(range.0 as u32), 0)
    }

    #[expect(non_upper_case_globals)]
    pub fn new(matrix: Option<u32>, range: Option<u32>, height: u32) -> Self {
        let (red, blue) = match matrix.map(|matrix| MFVideoTransferMatrix(matrix as i32)) {
            Some(MFVideoTransferMatrix_BT709) => (0.2126, 0.0722),
            Some(MFVideoTransferMatrix_BT601) => (0.299, 0.114),
            Some(MFVideoTransferMatrix_BT2020_10 | MFVideoTransferMatrix_BT2020_12) => {
                (0.2627, 0.0593)
            }
            // What films mean that do not say it.
            _ if height >= 720 => (0.2126, 0.0722),
            _ => (0.299, 0.114),
        };
        let full = range == Some(MFNominalRange_0_255.0 as u32);
        let (black, light, color) = if full {
            (0, 1.0, 1.0)
        } else {
            (16, 255.0 / 219.0, 255.0 / 224.0)
        };
        let green: f64 = 1.0 - red - blue;
        let whole = |number: f64| (number * 65536.0).round() as i32;
        Self {
            black,
            light: whole(light),
            red: whole(2.0 * (1.0 - red) * color),
            green: [
                whole(2.0 * (1.0 - blue) * blue / green * color),
                whole(2.0 * (1.0 - red) * red / green * color),
            ],
            blue: whole(2.0 * (1.0 - blue) * color),
        }
    }
}

impl Picture {
    pub fn at(self, place: Option<(u32, u32)>) -> Self {
        let (stride, rows) = place.unwrap_or((self.stride, self.rows));
        Self {
            stride,
            rows,
            ..self
        }
    }

    /// From the format of the samples, and that of the film.
    pub fn look(format: &IMFMediaType, native: &IMFMediaType) -> Result<Self> {
        // SAFETY: plain questions. The size of `area` is passed with it.
        unsafe {
            let size = format.GetUINT64(&MF_MT_FRAME_SIZE)?;
            let (width, height) = ((size >> 32) as u32, size as u32);
            let mut area = MFVideoArea::default();
            let shown = format
                .GetBlob(
                    &MF_MT_MINIMUM_DISPLAY_APERTURE,
                    std::slice::from_raw_parts_mut(
                        (&raw mut area).cast(),
                        size_of::<MFVideoArea>(),
                    ),
                    None,
                )
                .is_ok();
            let number = |key| {
                format
                    .GetUINT32(key)
                    .or_else(|_| native.GetUINT32(key))
                    .ok()
            };
            let whole = Picture {
                stride: format.GetUINT32(&MF_MT_DEFAULT_STRIDE).unwrap_or(width),
                rows: height,
                left: 0,
                top: 0,
                width,
                height,
                turn: number(&MF_MT_VIDEO_ROTATION).unwrap_or(0) % 360,
                colors: Colors::new(
                    number(&MF_MT_YUV_MATRIX),
                    number(&MF_MT_VIDEO_NOMINAL_RANGE),
                    height,
                ),
            };
            if !shown {
                return Ok(whole);
            }
            Ok(Picture {
                left: area.OffsetX.value.max(0) as u32,
                top: area.OffsetY.value.max(0) as u32,
                width: area.Area.cx.max(0) as u32,
                height: area.Area.cy.max(0) as u32,
                ..whole
            })
        }
    }
}

/// How many channels, and which, if the format says so.
pub fn channels_of(format: &IMFMediaType) -> Result<(u32, u32)> {
    // SAFETY: plain questions.
    unsafe {
        let channels = format.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)?;
        let mask = format.GetUINT32(&MF_MT_AUDIO_CHANNEL_MASK).unwrap_or(0);
        Ok((channels, mask))
    }
}

/// The kind and format that Windows knows a codec by.
pub fn known_as(codec: Codec) -> (GUID, GUID) {
    match codec {
        Codec::H264 => (MFMediaType_Video, MFVideoFormat_H264),
        Codec::Av1 => (MFMediaType_Video, MFVideoFormat_AV1),
        Codec::Vp9 => (MFMediaType_Video, MFVideoFormat_VP90),
        Codec::Aac => (MFMediaType_Audio, MFAudioFormat_AAC),
        Codec::Ac3 => (MFMediaType_Audio, MFAudioFormat_Dolby_AC3),
        Codec::Eac3 => (MFMediaType_Audio, MFAudioFormat_Dolby_DDPlus),
    }
}

/// Decoders that come with the store of Windows: two by Microsoft, and the one of Dolby that
/// makers of computers pay for. Since 24H2 Windows has no other for its sound (D-078). A sandbox
/// may read them, but Windows does not list them there. The last part is the name by which the
/// file knows them.
const FROM_STORE: [(&[GUID], &str, &str, &str); 3] = [
    (
        &[MFVideoFormat_VP90],
        "Microsoft.VP9VideoExtensions_8wekyb3d8bbwe",
        "x64\\msvp9dec_store.dll",
        "WebmMfVp8DecLib.MSMfVp9Dec",
    ),
    (
        &[MFVideoFormat_AV1],
        "Microsoft.AV1VideoExtension_8wekyb3d8bbwe",
        "x64\\av1decodermft_store.dll",
        "AV1DecMft",
    ),
    (
        &[MFAudioFormat_Dolby_AC3, MFAudioFormat_Dolby_DDPlus],
        "DolbyLaboratories.DolbyDigitalPlusDecoderOEM_rz1tebttyb220",
        "MFT\\x64\\DolbyDDPDecMft.dll",
        "CDDPlusDecTransform",
    ),
];

/// Where the files of `FROM_STORE` are on this computer. Empty for those that are missing. Only
/// works outside of the sandbox.
pub fn files_from_store() -> [String; 3] {
    FROM_STORE.map(|(_, family, file, _)| {
        let folder = folder_of(&HSTRING::from(family));
        folder.map_or(String::new(), |folder| format!("{folder}\\{file}"))
    })
}

fn folder_of(family: &HSTRING) -> Option<String> {
    // SAFETY: every size is asked for first, and passed along with the room of that size.
    unsafe {
        let (mut count, mut size) = (0, 0);
        let _ = GetPackagesByPackageFamily(family, &mut count, None, &mut size, None);
        let mut names = vec![PWSTR::null(); count as usize];
        let mut text = vec![0; size as usize];
        let (list, room) = (names.as_mut_ptr(), PWSTR(text.as_mut_ptr()));
        GetPackagesByPackageFamily(family, &mut count, Some(list), &mut size, Some(room))
            .ok()
            .ok()?;
        let name = PCWSTR(names.first()?.0);
        let mut size = 0;
        let _ = GetPackagePathByFullName(name, &mut size, None);
        let mut path = vec![0; size as usize];
        GetPackagePathByFullName(name, &mut size, Some(PWSTR(path.as_mut_ptr())))
            .ok()
            .ok()?;
        String::from_utf16(path.split(|c| *c == 0).next()?).ok()
    }
}

/// What `files_from_store` said, for a process in the sandbox.
pub static STORE: OnceLock<[String; 3]> = OnceLock::new();

/// The best decoder for this.
pub fn open(kind: GUID, format: GUID) -> Result<IMFTransform> {
    let place = FROM_STORE
        .iter()
        .position(|(own, ..)| own.contains(&format));
    if let (Some(place), Some(files)) = (place, STORE.get())
        && !files[place].is_empty()
    {
        return open_file(&files[place], FROM_STORE[place].3);
    }
    let found = decoders(kind, format);
    let found = found
        .first()
        .ok_or(Error::from(MF_E_TOPO_CODEC_NOT_FOUND))?;
    // SAFETY: a plain call.
    unsafe { found.ActivateObject() }
}

fn open_file(file: &str, name: &str) -> Result<IMFTransform> {
    type Get = unsafe extern "system" fn(Ref<HSTRING>, *mut Option<IActivationFactory>) -> HRESULT;
    // SAFETY: the file is one of `FROM_STORE`, from a folder where only Windows can write. Such
    // files must have this function, and it has this form. It stays loaded.
    unsafe {
        let library = LoadLibraryExW(&HSTRING::from(file), None, LOAD_WITH_ALTERED_SEARCH_PATH)?;
        let get = GetProcAddress(library, s!("DllGetActivationFactory"));
        let get: Get = std::mem::transmute(get.ok_or(Error::from(E_ABORT))?);
        let (name, mut factory) = (HSTRING::from(name), None);
        get(std::mem::transmute_copy(&name), &mut factory).ok()?;
        let factory = factory.ok_or(Error::from(E_ABORT))?;
        factory.ActivateInstance()?.cast()
    }
}

/// The decoders that Windows lists for this, the best one first.
fn decoders(kind: GUID, format: GUID) -> Vec<IMFActivate> {
    let category = if kind == MFMediaType_Video {
        MFT_CATEGORY_VIDEO_DECODER
    } else {
        MFT_CATEGORY_AUDIO_DECODER
    };
    let input = MFT_REGISTER_TYPE_INFO {
        guidMajorType: kind,
        guidSubtype: format,
    };
    let (mut found, mut count) = (std::ptr::null_mut(), 0);
    // SAFETY: the list of `count` objects belongs to the caller, who frees both.
    unsafe {
        let flags = MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_SORTANDFILTER;
        if MFTEnumEx(category, flags, Some(&input), None, &mut found, &mut count).is_err() {
            return Vec::new();
        }
        let all = (0..count as usize).filter_map(|n| found.add(n).read());
        let all = all.collect();
        CoTaskMemFree(Some(found.cast()));
        all
    }
}

thread_local! {
    /// The graphics card, once this thread has asked for it. `Some(None)` if there is none, or if it
    /// has failed.
    static GRAPHICS: RefCell<Option<Option<Graphics>>> = const { RefCell::new(None) };
}

fn card(codec: Codec, size: (u32, u32)) -> Option<Graphics> {
    GRAPHICS.with_borrow_mut(|card| {
        let known = card.as_ref();
        if known.is_none_or(|card| card.as_ref().is_some_and(|card| !card.decodes(codec, size))) {
            *card = Some(graphics(codec, size).ok());
        }
        card.clone().flatten()
    })
}

/// Whether a graphics card decodes VP9 in 4K.
pub fn has_card() -> bool {
    static HAS: OnceLock<bool> = OnceLock::new();
    *HAS.get_or_init(|| graphics(Codec::Vp9, (3840, 2160)).is_ok())
}

/// Films that are at least this large are decoded by the graphics card, if it can. That takes a
/// tenth of the work and of the power. The small ones of a feed are easy, and many at once.
const FOR_CARD: u32 = 640 * 360;

#[derive(Clone)]
struct Graphics {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    manager: IMFDXGIDeviceManager,
}

impl Graphics {
    fn decodes(&self, codec: Codec, (width, height): (u32, u32)) -> bool {
        let profile = match codec {
            Codec::H264 => D3D11_DECODER_PROFILE_H264_VLD_NOFGT,
            Codec::Vp9 => D3D11_DECODER_PROFILE_VP9_VLD_PROFILE0,
            Codec::Av1 => D3D11_DECODER_PROFILE_AV1_VLD_PROFILE0,
            _ => return false,
        };
        let wanted = D3D11_VIDEO_DECODER_DESC {
            Guid: profile,
            SampleWidth: width,
            SampleHeight: height,
            OutputFormat: DXGI_FORMAT_NV12,
        };
        // SAFETY: a plain question. Older cards do not know every kind.
        let ways = self
            .device
            .cast::<ID3D11VideoDevice>()
            .and_then(|device| unsafe { device.GetVideoDecoderConfigCount(&wanted) });
        ways.is_ok_and(|ways| ways > 0)
    }
}

/// The card that needs the least power of those that can decode this. In a laptop that is the one in
/// the processor, and the other one can rest.
fn graphics(codec: Codec, size: (u32, u32)) -> Result<Graphics> {
    // SAFETY: plain calls.
    let factory: IDXGIFactory6 = unsafe { CreateDXGIFactory1()? };
    for n in 0.. {
        // SAFETY: a plain call. It fails after the last card.
        let card: IDXGIAdapter =
            unsafe { factory.EnumAdapterByGpuPreference(n, DXGI_GPU_PREFERENCE_MINIMUM_POWER)? };
        if let Ok(card) = graphics_of(&card)
            && card.decodes(codec, size)
        {
            return Ok(card);
        }
    }
    unreachable!()
}

fn graphics_of(card: &IDXGIAdapter) -> Result<Graphics> {
    let (mut device, mut manager, mut number) = (None, None, 0);
    // SAFETY: plain calls with places that outlive them. Windows uses the device from several
    // threads, which it must be told.
    unsafe {
        D3D11CreateDevice(
            card,
            D3D_DRIVER_TYPE_UNKNOWN,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            None,
        )?;
        let device = device.ok_or(Error::from(E_ABORT))?;
        let _ = device
            .cast::<ID3D11Multithread>()?
            .SetMultithreadProtected(true);
        MFCreateDXGIDeviceManager(&mut number, &mut manager)?;
        let manager = manager.ok_or(Error::from(E_ABORT))?;
        manager.ResetDevice(&device, number)?;
        Ok(Graphics {
            context: device.GetImmediateContext()?,
            device,
            manager,
        })
    }
}

/// Left alone, Windows takes about ten threads with their own memory for each film, however small
/// it is. A feed has many small ones.
pub fn limit_threads(decoder: &ICodecAPI, (width, height): (u32, u32)) {
    // Windows refuses it without a sign.
    let threads: i32 = match width * height {
        ..=921_600 => 2,
        921_601..=2_088_960 => 4,
        _ => return,
    };
    // SAFETY: a plain call with values that outlive it. A decoder without this setting refuses.
    let _ = unsafe { decoder.SetValue(&CODECAPI_AVDecNumWorkerThreads, &VARIANT::from(threads)) };
}

/// Gives back what this thread has of the graphics card. The next decoder asks for it again.
pub fn leave_card() {
    GRAPHICS.with_borrow_mut(|card| *card = card.take().filter(Option::is_none));
}

/// So many pictures are on their way from the graphics card while it does the next ones.
/// Waiting for each would take longer than decoding it.
const ON_THE_WAY: usize = 2;

/// Brings pictures from the graphics card.
struct Card {
    graphics: Graphics,
    coming: VecDeque<Fetched>,
    /// Places in memory that can be used again.
    spare: Rc<RefCell<Vec<ID3D11Texture2D>>>,
}

pub struct Fetched {
    time: f64,
    length: f64,
    rows: u32,
    texture: ID3D11Texture2D,
    context: ID3D11DeviceContext,
    spare: Rc<RefCell<Vec<ID3D11Texture2D>>>,
}

impl Drop for Fetched {
    fn drop(&mut self) {
        self.spare.borrow_mut().push(self.texture.clone());
    }
}

impl Card {
    fn fetch(&mut self, sample: &IMFSample) -> Result<()> {
        // SAFETY: plain calls with places that outlive them. The texture stays with its sample
        // until the card has copied it: Windows counts who uses it.
        unsafe {
            let buffer: IMFDXGIBuffer = sample.GetBufferByIndex(0)?.cast()?;
            let mut texture = None::<ID3D11Texture2D>;
            buffer.GetResource(&ID3D11Texture2D::IID, (&raw mut texture).cast())?;
            let texture = texture.ok_or(Error::from(E_ABORT))?;
            let mut about = D3D11_TEXTURE2D_DESC::default();
            texture.GetDesc(&mut about);
            let fits = |spare: &ID3D11Texture2D| {
                let mut own = D3D11_TEXTURE2D_DESC::default();
                spare.GetDesc(&mut own);
                (own.Width, own.Height, own.Format) == (about.Width, about.Height, about.Format)
            };
            let spare = self.spare.borrow_mut().pop().filter(fits);
            let own = match spare {
                Some(own) => own,
                None => {
                    let about = D3D11_TEXTURE2D_DESC {
                        ArraySize: 1,
                        Usage: D3D11_USAGE_STAGING,
                        BindFlags: 0,
                        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                        MiscFlags: 0,
                        ..about
                    };
                    let mut own = None;
                    let device = &self.graphics.device;
                    device.CreateTexture2D(&about, None, Some(&mut own))?;
                    own.ok_or(Error::from(E_ABORT))?
                }
            };
            let place = buffer.GetSubresourceIndex()?;
            let context = &self.graphics.context;
            context.CopySubresourceRegion(&own, 0, 0, 0, 0, &texture, place, None);
            context.Flush();
            self.coming.push_back(Fetched {
                time: sample.GetSampleTime()? as f64 / 1e7,
                length: sample.GetSampleDuration().unwrap_or(0) as f64 / 1e7,
                rows: about.Height,
                texture: own,
                context: context.clone(),
                spare: self.spare.clone(),
            });
            Ok(())
        }
    }
}

/// Something decoded: from the processor, or from the graphics card.
pub enum Data {
    Sample(IMFSample),
    Card(Fetched),
}

impl Data {
    pub fn time(&self) -> f64 {
        match self {
            // SAFETY: a plain question.
            Self::Sample(sample) => unsafe { sample.GetSampleTime() }.unwrap_or(0) as f64 / 1e7,
            Self::Card(fetched) => fetched.time,
        }
    }

    pub fn length(&self) -> f64 {
        match self {
            // SAFETY: a plain question.
            Self::Sample(sample) => unsafe { sample.GetSampleDuration() }.unwrap_or(0) as f64 / 1e7,
            Self::Card(fetched) => fetched.length,
        }
    }

    /// Gives the bytes to `read`. From the graphics card also how many are from one row to the
    /// next, and how many rows there are: it has its own way.
    pub fn read<T>(&self, read: impl FnOnce(&[u8], Option<(u32, u32)>) -> Result<T>) -> Result<T> {
        // SAFETY: the bytes stay where they are until `Unlock` or `Unmap`, and `read` cannot
        // keep them. A picture of the card has half as many rows for the colors, after the others.
        unsafe {
            match self {
                Self::Sample(sample) => {
                    let buffer = sample.ConvertToContiguousBuffer()?;
                    let (mut data, mut size) = (std::ptr::null_mut(), 0);
                    buffer.Lock(&mut data, None, Some(&mut size))?;
                    let result = read(std::slice::from_raw_parts(data, size as usize), None);
                    buffer.Unlock()?;
                    result
                }
                Self::Card(fetched) => {
                    let mut place = D3D11_MAPPED_SUBRESOURCE::default();
                    let (context, texture) = (&fetched.context, &fetched.texture);
                    context.Map(texture, 0, D3D11_MAP_READ, 0, Some(&mut place))?;
                    let size = place.RowPitch as usize * fetched.rows as usize * 3 / 2;
                    let data = std::slice::from_raw_parts(place.pData.cast(), size);
                    let result = read(data, Some((place.RowPitch, fetched.rows)));
                    context.Unmap(texture, 0);
                    result
                }
            }
        }
    }
}

/// One step of Windows that turns samples into others.
struct Step(IMFTransform);

impl Step {
    fn give(&self, sample: &IMFSample) -> Result<()> {
        // SAFETY: a plain call.
        unsafe { self.0.ProcessInput(0, sample, 0) }
    }

    /// The next finished sample, if there is one. `changed` is called when the format of the
    /// output is another one from here on.
    fn take(&self, changed: impl Fn() -> Result<()>) -> Result<Option<IMFSample>> {
        // SAFETY: the sample lives until the call is over, and what Windows put beside it is freed.
        unsafe {
            loop {
                let about = self.0.GetOutputStreamInfo(0)?;
                let brings = MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32;
                let sample = if about.dwFlags & brings != 0 {
                    None
                } else {
                    let sample = MFCreateSample()?;
                    sample.AddBuffer(&MFCreateMemoryBuffer(about.cbSize.max(1))?)?;
                    Some(sample)
                };
                let mut out = [MFT_OUTPUT_DATA_BUFFER {
                    pSample: ManuallyDrop::new(sample),
                    ..Default::default()
                }];
                let mut status = 0;
                let result = self.0.ProcessOutput(0, &mut out, &mut status);
                let [out] = out;
                let sample = ManuallyDrop::into_inner(out.pSample);
                drop(ManuallyDrop::into_inner(out.pEvents));
                match result {
                    Ok(()) => return Ok(sample),
                    Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(None),
                    Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => changed()?,
                    Err(e) => return Err(e),
                }
            }
        }
    }

    /// Everything that is still inside comes out next.
    fn finish(&self) -> Result<()> {
        // SAFETY: a plain call.
        unsafe { self.0.ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0) }
    }

    /// Takes the first kind of output that is `wanted`.
    fn choose(&self, wanted: GUID) -> Result<IMFMediaType> {
        for n in 0.. {
            // SAFETY: plain calls. The first one fails after the last kind.
            unsafe {
                let format = self.0.GetOutputAvailableType(0, n)?;
                if format.GetGUID(&MF_MT_SUBTYPE)? == wanted {
                    self.0.SetOutputType(0, &format, 0)?;
                    return Ok(format);
                }
            }
        }
        unreachable!()
    }
}

fn sample_of(data: &[u8], time: i64, length: i64) -> Result<IMFSample> {
    let size = u32::try_from(data.len()).map_err(|_| Error::from(E_ABORT))?;
    // SAFETY: Windows gives room for `size` bytes, until `Unlock`.
    unsafe {
        let buffer = MFCreateMemoryBuffer(size)?;
        let mut room = std::ptr::null_mut();
        buffer.Lock(&mut room, None, None)?;
        std::ptr::copy_nonoverlapping(data.as_ptr(), room, data.len());
        buffer.Unlock()?;
        buffer.SetCurrentLength(size)?;
        let sample = MFCreateSample()?;
        sample.AddBuffer(&buffer)?;
        // Windows counts in tenths of a millionth.
        sample.SetSampleTime(time * 10)?;
        sample.SetSampleDuration(length * 10)?;
        Ok(sample)
    }
}

fn sound_type(rate: u32, channels: u32) -> Result<IMFMediaType> {
    // SAFETY: plain calls.
    unsafe {
        let format = MFCreateMediaType()?;
        format.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        format.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float)?;
        format.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, rate)?;
        format.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, channels)?;
        format.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 32)?;
        format.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4 * channels)?;
        format.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 4 * channels * rate)?;
        Ok(format)
    }
}

/// The parts that a decoder of H.264 needs before the first picture, each after a mark.
fn h264_settings(config: &[u8]) -> Option<(usize, Vec<u8>)> {
    let size = usize::from(config.get(4)? & 3) + 1;
    let mut out = Vec::new();
    let mut rest = config.get(5..)?;
    for list in 0..2 {
        let (count, after) = rest.split_first()?;
        rest = after;
        for _ in 0..if list == 0 { count & 31 } else { *count } {
            let (length, after) = rest.split_at_checked(2)?;
            let length = usize::from(length[0]) << 8 | usize::from(length[1]);
            let (part, after) = after.split_at_checked(length)?;
            out.extend([0, 0, 0, 1]);
            out.extend(part);
            rest = after;
        }
    }
    Some((size, out))
}

/// Films write the length before each part of a picture. The decoder wants a mark there.
fn h264_marks(data: &[u8], size: usize, out: &mut Vec<u8>) -> Option<()> {
    let mut rest = data;
    while !rest.is_empty() {
        let (length, after) = rest.split_at_checked(size)?;
        let length = length.iter().fold(0, |n, b| n << 8 | usize::from(*b));
        let (part, after) = after.split_at_checked(length)?;
        out.extend([0, 0, 0, 1]);
        out.extend(part);
        rest = after;
    }
    Some(())
}

struct Decoder {
    format: Arc<Format>,
    step: Step,
    wanted: GUID,
    input: IMFMediaType,
    /// Makes the sound have as many samples in a second as the speakers.
    rate: Option<Step>,
    h264: Option<(usize, Vec<u8>)>,
    finished: bool,
    on_card: Option<Card>,
    channels: (u32, u32),
}

impl Decoder {
    fn new(format: Arc<Format>) -> Result<Self> {
        let (kind, name) = known_as(format.codec);
        let wanted = if kind == MFMediaType_Video {
            MFVideoFormat_NV12
        } else {
            MFAudioFormat_Float
        };
        let step = Step(open(kind, name)?);
        // SAFETY: plain calls with values that outlive them.
        unsafe {
            let mut on_card = None;
            let input = MFCreateMediaType()?;
            input.SetGUID(&MF_MT_MAJOR_TYPE, &kind)?;
            input.SetGUID(&MF_MT_SUBTYPE, &name)?;
            if kind == MFMediaType_Video {
                let size = u64::from(format.width) << 32 | u64::from(format.height);
                input.SetUINT64(&MF_MT_FRAME_SIZE, size)?;
            } else {
                input.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, format.rate)?;
                input.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, format.channels)?;
            }
            if format.codec == Codec::Aac {
                // Twelve bytes about how it is packed (plain, any level), then the settings.
                let about = [&[0, 0, 0xfe, 0, 0, 0, 0, 0, 0, 0, 0, 0], &format.config[..]];
                input.SetBlob(&MF_MT_USER_DATA, &about.concat())?;
            }
            if let Ok(wishes) = step.0.GetAttributes() {
                // Otherwise it holds back a second of the film, which may be all that there is.
                // The others do not, and are five times slower with it.
                if format.codec == Codec::H264 {
                    let _ = wishes.SetUINT32(&MF_LOW_LATENCY, 1);
                }
                // The tests have small films, and check this way too.
                if (cfg!(test) || format.width * format.height >= FOR_CARD)
                    && wishes.GetUINT32(&MF_SA_D3D11_AWARE).unwrap_or(0) != 0
                    && let Some(card) = card(format.codec, (format.width, format.height))
                {
                    let manager = card.manager.as_raw() as usize;
                    step.0
                        .ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, manager)?;
                    on_card = Some(Card {
                        graphics: card,
                        coming: VecDeque::new(),
                        spare: Rc::default(),
                    });
                }
            }
            if kind == MFMediaType_Video
                && let Ok(settings) = step.0.cast::<ICodecAPI>()
            {
                limit_threads(&settings, (format.width, format.height));
            }
            step.0.SetInputType(0, &input, 0)?;
            let mut decoder = Self {
                h264: match format.codec {
                    Codec::H264 => Some(
                        h264_settings(&format.config)
                            .ok_or(Error::from(MF_E_INVALID_STREAM_DATA))?,
                    ),
                    _ => None,
                },
                format,
                step,
                wanted,
                input,
                rate: None,
                finished: false,
                on_card,
                channels: (0, 0),
            };
            let output = decoder.step.choose(wanted)?;
            if kind == MFMediaType_Audio {
                decoder.adjust(&output)?;
            }
            let _ = decoder
                .step
                .0
                .ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0);
            Ok(decoder)
        }
    }

    /// As many samples in a second as the speakers have.
    fn adjust(&mut self, output: &IMFMediaType) -> Result<()> {
        // SAFETY: plain calls. The object is one of Windows, named by its number.
        unsafe {
            let rate = output.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)?;
            self.channels = channels_of(output)?;
            if rate == RATE {
                self.rate = None;
                return Ok(());
            }
            let step: IMFTransform =
                CoCreateInstance(&CLSID_AudioResamplerMediaObject, None, CLSCTX_INPROC_SERVER)?;
            step.SetInputType(0, output, 0)?;
            step.SetOutputType(0, &sound_type(RATE, self.channels.0)?, 0)?;
            step.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            self.rate = Some(Step(step));
            Ok(())
        }
    }

    fn give(&self, sample: &Sample) -> Result<()> {
        let mut marked = Vec::new();
        let data = match &self.h264 {
            Some((size, settings)) => {
                if sample.key {
                    marked.extend(settings);
                }
                h264_marks(&sample.data, *size, &mut marked)
                    .ok_or(Error::from(MF_E_INVALID_STREAM_DATA))?;
                &marked
            }
            None => &*sample.data,
        };
        let sample = sample_of(data, sample.time, sample.length)?;
        self.step.give(&sample)
    }

    /// What is ready. `all` also gives the pictures that could still take a moment.
    fn next(&mut self, all: bool) -> Result<Option<Data>> {
        loop {
            let sample = self.take()?;
            let Some(card) = &mut self.on_card else {
                return Ok(sample.map(Data::Sample));
            };
            let more = sample.is_some();
            if let Some(sample) = sample {
                card.fetch(&sample)?;
            }
            if card.coming.len() > ON_THE_WAY || !more {
                let ready = all || self.finished || card.coming.len() > ON_THE_WAY;
                let next = ready.then(|| card.coming.pop_front()).flatten();
                return Ok(next.map(Data::Card));
            }
        }
    }

    fn take(&mut self) -> Result<Option<IMFSample>> {
        loop {
            if let Some(rate) = &self.rate
                && let Some(done) = rate.take(|| Ok(()))?
            {
                return Ok(Some(done));
            }
            let changed = Cell::new(None);
            let done = self.step.take(|| {
                changed.set(Some(self.step.choose(self.wanted)?));
                Ok(())
            })?;
            if let Some(output) = changed.take()
                && self.format.codec.kind() == Kind::Sound
            {
                self.adjust(&output)?;
            }
            match (done, &self.rate) {
                (Some(done), Some(rate)) => rate.give(&done)?,
                (done, _) => return Ok(done),
            }
        }
    }

    fn finish(&mut self) -> Result<()> {
        self.finished = true;
        self.step.finish()
    }
}

/// One track of a film, decoded piece by piece.
struct Track {
    kind: Kind,
    place: Place,
    decoder: Option<Decoder>,
    /// Waits until the decoder before it has given all it had.
    next: Option<Sample>,
    /// The time of the last thing that came out.
    until: i64,
}

impl Track {
    fn next(&mut self, film: &Film) -> Result<Got> {
        let result = self.decode(film);
        if result.is_err() && self.decoder.as_ref().is_some_and(|d| d.on_card.is_some()) {
            // Its driver was replaced, or the computer slept. The processor takes over, from the
            // last picture before that needs no other.
            GRAPHICS.set(Some(None));
            (self.decoder, self.next) = (None, None);
            self.place = Place::new(self.until);
            return self.decode(film);
        }
        if let Ok(Got::Sample(data)) = &result {
            self.until = (data.time() * SECOND as f64) as i64;
        }
        result
    }

    fn decode(&mut self, film: &Film) -> Result<Got> {
        loop {
            if let Some(decoder) = &mut self.decoder {
                if let Some(data) = decoder.next(false)? {
                    return Ok(Got::Sample(data));
                }
                if decoder.finished {
                    self.decoder = None;
                }
            }
            let sample = match self.next.take() {
                Some(sample) => sample,
                None => match film.next(self.kind, &mut self.place) {
                    Next::Sample(sample) => sample,
                    Next::Wait => {
                        let last = self.decoder.as_mut().map(|decoder| decoder.next(true));
                        let last = last.transpose()?.flatten();
                        return Ok(last.map_or(Got::Wait, Got::Sample));
                    }
                    Next::End => match &mut self.decoder {
                        Some(decoder) => {
                            decoder.finish()?;
                            continue;
                        }
                        None => return Ok(Got::End),
                    },
                },
            };
            match &mut self.decoder {
                Some(decoder) if Arc::ptr_eq(&decoder.format, &sample.format) => {}
                // The same settings again, as after a jump to a place that was brought before.
                Some(decoder) if decoder.format == sample.format => {
                    decoder.format = sample.format.clone();
                }
                Some(decoder) => {
                    decoder.finish()?;
                    self.next = Some(sample);
                    continue;
                }
                None => self.decoder = Some(Decoder::new(sample.format.clone())?),
            }
            if let Some(decoder) = &self.decoder {
                decoder.give(&sample)?;
            }
        }
    }
}

/// What `media::Source` is for a whole file.
pub struct Pieces {
    film: Arc<Film>,
    picture: Track,
    sound: Track,
    pub formats: [Option<Arc<Format>>; 2],
}

impl Pieces {
    pub fn new(film: Arc<Film>, formats: [Option<Arc<Format>>; 2]) -> Self {
        let track = |kind| Track {
            kind,
            place: Place::new(0),
            decoder: None,
            next: None,
            until: 0,
        };
        Self {
            film,
            picture: track(Kind::Picture),
            sound: track(Kind::Sound),
            formats,
        }
    }

    pub fn next(&mut self, kind: Kind) -> Result<Got> {
        match kind {
            Kind::Picture => self.picture.next(&self.film),
            Kind::Sound => self.sound.next(&self.film),
        }
    }

    pub fn channels(&self) -> Result<(u32, u32)> {
        let decoder = self.sound.decoder.as_ref();
        Ok(decoder
            .ok_or(Error::from(MF_E_INVALID_STREAM_DATA))?
            .channels)
    }

    /// Where the picture is in what the decoder gives now.
    pub fn look(&self) -> Result<Picture> {
        let decoder = self.picture.decoder.as_ref();
        let decoder = decoder.ok_or(Error::from(MF_E_INVALID_STREAM_DATA))?;
        // SAFETY: a plain question.
        let output = unsafe { decoder.step.0.GetOutputCurrentType(0)? };
        Picture::look(&output, &decoder.input)
    }

    pub fn go_to(&mut self, time: f64) {
        let time = (time * SECOND as f64) as i64;
        for track in [&mut self.picture, &mut self.sound] {
            track.place = Place::new(time);
            track.decoder = None;
            track.next = None;
            track.until = time;
        }
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

    use super::*;

    #[test]
    fn small_films_get_few_threads() {
        // SAFETY: once for this thread, before any other use of COM on it.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        unsafe { MFStartup(MF_VERSION, MFSTARTUP_LITE) }.unwrap();
        let (kind, name) = known_as(Codec::H264);
        let decoder: ICodecAPI = open(kind, name).unwrap().cast().unwrap();
        let threads = || {
            let value = unsafe { decoder.GetValue(&CODECAPI_AVDecNumWorkerThreads) }.unwrap();
            i32::try_from(&value).unwrap()
        };
        let own = threads();
        limit_threads(&decoder, (3840, 2160));
        assert_eq!(threads(), own);
        limit_threads(&decoder, (1920, 1080));
        assert_eq!(threads(), 4);
        limit_threads(&decoder, (460, 816));
        assert_eq!(threads(), 2);
    }

    /// As a page has to open them, which gets no list.
    #[test]
    fn decoders_of_the_store_open_by_their_files() {
        for (file, (.., name)) in files_from_store().iter().zip(FROM_STORE) {
            if file.is_empty() {
                println!("{name}: not on this computer");
                continue;
            }
            assert!(std::path::Path::new(file).is_file(), "{file}");
            // SAFETY: once for this thread.
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            open_file(file, name).unwrap();
            // The file of Dolby gives the only thing it has under every name.
            if name != "CDDPlusDecTransform" {
                assert!(open_file(file, "Another.Name").is_err());
            }
        }
        assert!(open_file("C:\\no\\such.dll", "x").is_err());
    }

    /// Bits of a frame, the first one first.
    #[derive(Default)]
    struct Bits(Vec<bool>);

    impl Bits {
        fn add(&mut self, count: u32, value: u32) {
            self.0
                .extend((0..count).rev().map(|bit| value >> bit & 1 != 0));
        }

        fn zeros(&mut self, count: u32) {
            self.add(count, 0);
        }

        fn bytes(&self, size: usize) -> Vec<u8> {
            let mut bytes = vec![0; size];
            for (n, _) in self.0.iter().enumerate().filter(|(_, bit)| **bit) {
                bytes[n / 8] |= 0x80 >> (n % 8);
            }
            bytes
        }
    }

    fn checksum(bytes: &[u8]) -> u16 {
        bytes.iter().fold(0, |sum, byte| {
            (0..8).fold(sum ^ u16::from(*byte) << 8, |sum, _| {
                sum << 1 ^ if sum & 0x8000 != 0 { 0x8005 } else { 0 }
            })
        })
    }

    /// A frame of Dolby Digital, or Dolby Digital Plus, made after the open standard ATSC A/52:
    /// 5.1 channels, all silent but the left one in the back, which has noise.
    fn dolby(plus: bool) -> Vec<u8> {
        const SIZE: usize = 1536;
        // Left, center, right, back left, back right. A channel without bits for its sound is
        // filled with noise where this is set.
        const NOISE: u32 = 0b00010;
        let mut bits = Bits::default();
        bits.add(16, 0x0b77);
        if plus {
            bits.zeros(5);
            bits.add(11, SIZE as u32 / 2 - 1);
            // 48,000 samples in a second, and six blocks.
            bits.add(4, 0b0011);
            bits.add(3, 7);
            bits.add(1, 1);
            bits.add(5, 16);
            bits.add(5, 27);
            bits.zeros(4);
            // About the frame: each block says how it is, and has its own noise.
            bits.add(2, 0b10);
            bits.zeros(4);
            bits.add(1, 1);
            bits.zeros(5);
            // No coupling.
            bits.zeros(1 + 5);
            // New exponents in the first block only.
            bits.add(10, 0b11_1111_1111);
            bits.zeros(5 * 10);
            bits.add(6, 0b100000);
            bits.zeros(5 * 5);
            bits.zeros(6 + 4);
            bits.zeros(1);
        } else {
            bits.zeros(16);
            // 48,000 samples and 384,000 bits in a second.
            bits.add(8, 28);
            bits.add(5, 8);
            bits.zeros(3);
            bits.add(3, 7);
            bits.zeros(4);
            bits.add(1, 1);
            bits.add(5, 27);
            bits.zeros(4);
            bits.add(1, 1);
            bits.zeros(3);
        }
        for block in 0..6 {
            let first = block == 0;
            if !plus {
                bits.zeros(5);
            }
            bits.add(5, NOISE);
            bits.zeros(1);
            match (plus, first) {
                (true, _) => bits.zeros(1),
                (false, true) => {
                    bits.add(2, 0b10);
                    bits.add(10, 0b11_1111_1111);
                    bits.add(1, 1);
                }
                (false, false) => bits.zeros(1 + 10 + 1),
            }
            if first {
                bits.zeros(5 * 6);
                for channel in 0..5 {
                    // Quiet, but for the one with noise. The same everywhere.
                    bits.add(4, if channel == 3 { 3 } else { 15 });
                    (0..6).for_each(|_| bits.add(7, 62));
                    bits.zeros(2);
                }
                bits.add(4, 15);
                (0..2).for_each(|_| bits.add(7, 62));
            }
            if plus {
                bits.zeros(1);
            } else if first {
                bits.add(1, 1);
                bits.zeros(11);
                bits.add(1, 1);
                bits.zeros(6 + 5 * 7 + 7);
                bits.zeros(2);
            } else {
                bits.zeros(4);
            }
        }
        let mut bytes = bits.bytes(SIZE);
        if !plus {
            // The first sum stands before what it is about.
            let part = SIZE * 5 / 8;
            let single: Vec<u16> = (0..16)
                .map(|bit| {
                    let mut only = vec![0; part - 2];
                    only[..2].copy_from_slice(&(1u16 << bit).to_be_bytes());
                    checksum(&only)
                })
                .collect();
            let rest = checksum(&bytes[2..part]);
            let sum = (0..=u16::MAX).find(|sum| {
                let own = (0..16).filter(|bit| sum >> bit & 1 != 0);
                own.fold(rest, |all, bit| all ^ single[bit]) == 0
            });
            bytes[2..4].copy_from_slice(&sum.unwrap().to_be_bytes());
            assert_eq!(checksum(&bytes[2..part]), 0);
        }
        let sum = checksum(&bytes[2..SIZE - 2]);
        bytes[SIZE - 2..].copy_from_slice(&sum.to_be_bytes());
        bytes
    }

    #[test]
    fn dolby_sound_comes_out_of_the_right_speaker() {
        // SAFETY: once for this thread.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        unsafe { MFStartup(MF_VERSION, MFSTARTUP_LITE) }.unwrap();
        for codec in [Codec::Ac3, Codec::Eac3] {
            let format = Arc::new(Format {
                codec,
                config: Vec::new(),
                width: 0,
                height: 0,
                rate: RATE,
                channels: 6,
            });
            let Ok(mut decoder) = Decoder::new(format.clone()) else {
                println!("{codec:?}: no decoder on this computer");
                continue;
            };
            let data = Arc::new(dolby(codec == Codec::Eac3));
            let length = SECOND * 1536 / i64::from(RATE);
            let mut loud = [0f32; 8];
            for n in 0..20 {
                let sample = Sample {
                    time: n * length,
                    decode: n * length,
                    length,
                    key: true,
                    format: format.clone(),
                    data: data.clone(),
                };
                decoder.give(&sample).unwrap();
                while let Some(data) = decoder.next(false).unwrap() {
                    let channels = decoder.channels.0 as usize;
                    data.read(|bytes, _| {
                        let samples = bytes
                            .as_chunks::<4>()
                            .0
                            .iter()
                            .map(|b| f32::from_le_bytes(*b));
                        let samples: Vec<f32> = samples.collect();
                        for frame in samples.chunks_exact(channels) {
                            let frame = crate::sound::spread(frame, decoder.channels.1);
                            for (most, now) in loud.iter_mut().zip(frame) {
                                *most = most.max(now.abs());
                            }
                        }
                        Ok(())
                    })
                    .unwrap();
                }
            }
            println!("{codec:?}: {:?} {loud:?}", decoder.channels);
            // Without speakers at the sides, the ones in the back are there.
            let there = loud[4].max(loud[6]);
            assert!(there > 0.01, "{codec:?} {loud:?}");
            for (n, other) in loud.iter().enumerate().filter(|(n, _)| ![4, 6].contains(n)) {
                assert!(*other < there / 100.0, "{codec:?} {n} {loud:?}");
            }
        }
    }

    #[test]
    fn parts_of_a_picture_get_their_marks() {
        let config = [1, 77, 64, 13, 0xff, 0xe1, 0, 2, 7, 8, 1, 0, 1, 9];
        let (size, settings) = h264_settings(&config).unwrap();
        assert_eq!(
            (size, &settings[..]),
            (4, &[0, 0, 0, 1, 7, 8, 0, 0, 0, 1, 9][..])
        );
        let mut out = Vec::new();
        h264_marks(&[0, 0, 0, 2, 5, 6, 0, 0, 0, 1, 7], 4, &mut out).unwrap();
        assert_eq!(out, [0, 0, 0, 1, 5, 6, 0, 0, 0, 1, 7]);
        for length in 0..config.len() {
            assert!(h264_settings(&config[..length]).is_none(), "{length}");
        }
        assert!(h264_marks(&[0, 0, 0, 9, 5], 4, &mut out).is_none());
    }
}
