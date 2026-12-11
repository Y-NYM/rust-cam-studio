use super::desktop_camera::{decode_frame, Capture};
use image::RgbaImage;
use nokhwa::utils::{FrameFormat, Resolution};
use std::ffi::c_void;
use std::ptr::null_mut;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::time::{Duration, Instant};
use windows::core::{implement, Result as WinResult, GUID, HRESULT, PWSTR, Ref};
use windows::Win32::Media::MediaFoundation::{
    MFVideoFormat_MJPG as MJPG, MFVideoFormat_NV12 as NV12, MFVideoFormat_RGB24 as RGB24,
    MFVideoFormat_RGB32 as RGB32, MFVideoFormat_YUY2 as YUY2, *,
};
use windows::Win32::System::Com::{
    CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_MULTITHREADED,
};

const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
const ALL_STREAMS: u32 = MF_SOURCE_READER_ALL_STREAMS.0 as u32;

struct MediaFoundation;

impl MediaFoundation {
    fn start() -> WinResult<Self> {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            if let Err(error) = MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET) {
                CoUninitialize();
                return Err(error);
            }
        }
        Ok(Self)
    }
}

impl Drop for MediaFoundation {
    fn drop(&mut self) {
        unsafe {
            let _ = MFShutdown();
            CoUninitialize();
        }
    }
}

// Media Foundation allocates the array and gives us one COM reference per entry.
fn devices() -> WinResult<Vec<IMFActivate>> {
    unsafe {
        let attrs = attributes(1)?;
        attrs.SetGUID(
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
        )?;
        let mut items = null_mut();
        let mut count = 0;
        MFEnumDeviceSources(&attrs, &mut items, &mut count)?;
        let devices = (0..count as usize)
            .filter_map(|index| items.add(index).read())
            .collect();
        CoTaskMemFree(Some(items.cast()));
        Ok(devices)
    }
}

unsafe fn attributes(capacity: u32) -> WinResult<IMFAttributes> {
    let mut attrs = None;
    unsafe { MFCreateAttributes(&mut attrs, capacity)? };
    attrs.ok_or_else(|| windows::core::Error::from_hresult(windows::Win32::Foundation::E_POINTER))
}

fn device_name(device: &IMFActivate, index: usize) -> String {
    unsafe {
        let mut value = PWSTR::null();
        let mut length = 0;
        if device
            .GetAllocatedString(&MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME, &mut value, &mut length)
            .is_ok()
            && !value.is_null()
        {
            let name = String::from_utf16_lossy(std::slice::from_raw_parts(value.0, length as usize));
            CoTaskMemFree(Some(value.0.cast::<c_void>()));
            return name;
        }
    }
    format!("Камера {}", index + 1)
}

type Sample = Result<(u32, Option<Vec<u8>>), String>;

#[implement(IMFSourceReaderCallback)]
struct ReaderCallback {
    samples: SyncSender<Sample>,
}

impl IMFSourceReaderCallback_Impl for ReaderCallback_Impl {
    fn OnReadSample(
        &self,
        status: HRESULT,
        _: u32,
        flags: u32,
        _: i64,
        sample: Ref<IMFSample>,
    ) -> WinResult<()> {
        let result = status
            .ok()
            .and_then(|_| sample.as_ref().map(copy_sample).transpose())
            .map(|bytes| (flags, bytes))
            .map_err(|error| error.to_string());
        let _ = self.samples.try_send(result);
        Ok(())
    }

    fn OnFlush(&self, _: u32) -> WinResult<()> {
        Ok(())
    }

    fn OnEvent(&self, _: u32, _: Ref<IMFMediaEvent>) -> WinResult<()> {
        Ok(())
    }
}

fn copy_sample(sample: &IMFSample) -> WinResult<Vec<u8>> {
    unsafe {
        let buffer = sample.ConvertToContiguousBuffer()?;
        let mut bytes = null_mut();
        let mut length = 0;
        buffer.Lock(&mut bytes, None, Some(&mut length))?;
        let result = if bytes.is_null() || length == 0 {
            Vec::new()
        } else {
            std::slice::from_raw_parts(bytes, length as usize).to_vec()
        };
        buffer.Unlock()?;
        Ok(result)
    }
}

struct DeviceReader<'a> {
    reader: Option<IMFSourceReader>,
    samples: Receiver<Sample>,
    pending: bool,
    format: Option<SampleFormat>,
    activation: &'a IMFActivate,
}

impl<'a> DeviceReader<'a> {
    fn open(activation: &'a IMFActivate) -> WinResult<Self> {
        let (send, samples) = mpsc::sync_channel(1);
        let callback: IMFSourceReaderCallback = ReaderCallback { samples: send }.into();
        let mut result = Self { reader: None, samples, pending: false, format: None, activation };
        unsafe {
            let attrs = attributes(2)?;
            attrs.SetUnknown(&MF_SOURCE_READER_ASYNC_CALLBACK, &callback)?;
            attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
            let source: IMFMediaSource = activation.ActivateObject()?;
            result.reader = Some(MFCreateSourceReaderFromMediaSource(&source, &attrs)?);
            result.reader().SetStreamSelection(ALL_STREAMS, false)?;
            result.reader().SetStreamSelection(VIDEO, true)?;
        }
        Ok(result)
    }

    fn reader(&self) -> &IMFSourceReader {
        self.reader.as_ref().expect("open source reader")
    }

    fn request_frame(&mut self) -> Result<(), String> {
        if !self.pending {
            unsafe { self.reader().ReadSample(VIDEO, 0, None, None, None, None) }
                .map_err(|error| error.to_string())?;
            self.pending = true;
        }
        Ok(())
    }

    fn next(&mut self, capture: &Capture, timeout: Duration) -> Result<Option<RgbaImage>, String> {
        let deadline = Instant::now() + timeout;
        while !capture.stopped() && Instant::now() < deadline {
            self.request_frame()?;
            match self.samples.recv_timeout(Duration::from_millis(40)) {
                Ok(sample) => {
                    self.pending = false;
                    let (flags, bytes) = sample?;
                    if flags & (MF_SOURCE_READERF_ERROR.0 | MF_SOURCE_READERF_ENDOFSTREAM.0) as u32 != 0 {
                        return Err("Поток камеры прерван".into());
                    }
                    let changed = MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 | MF_SOURCE_READERF_NATIVEMEDIATYPECHANGED.0;
                    if flags & changed as u32 != 0 {
                        self.format = None;
                    }
                    if let Some(bytes) = bytes.filter(|bytes| !bytes.is_empty()) {
                        let format = match self.format {
                            Some(format) => format,
                            None => {
                                let media_type = unsafe { self.reader().GetCurrentMediaType(VIDEO) }
                                    .map_err(|error| error.to_string())?;
                                let format = SampleFormat::read(&media_type)?;
                                self.format = Some(format);
                                format
                            }
                        };
                        self.request_frame()?;
                        return decode_sample(format, &bytes).map(Some);
                    }
                }
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => return Err("Поток камеры прерван".into()),
            }
        }
        if capture.stopped() {
            Ok(None)
        } else {
            Err("Истекло время ожидания кадра".into())
        }
    }
}

impl Drop for DeviceReader<'_> {
    fn drop(&mut self) {
        // Releasing the reader cancels the pending async request before reopening.
        drop(self.reader.take());
        unsafe { let _ = self.activation.ShutdownObject(); }
    }
}

#[derive(Clone, Copy)]
struct Mode {
    index: u32,
    width: u32,
    height: u32,
    fps: f64,
    subtype: GUID,
}

#[derive(Clone, Copy)]
enum CaptureMode {
    Native(Mode),
    ConvertedRgb,
    Default,
}

fn native_modes(reader: &IMFSourceReader) -> Vec<Mode> {
    let mut modes = Vec::new();
    for index in 0.. {
        let Ok(media_type) = (unsafe { reader.GetNativeMediaType(VIDEO, index) }) else { break };
        let Ok(size) = (unsafe { media_type.GetUINT64(&MF_MT_FRAME_SIZE) }) else { continue };
        let Ok(subtype) = (unsafe { media_type.GetGUID(&MF_MT_SUBTYPE) }) else { continue };
        let rate = unsafe { media_type.GetUINT64(&MF_MT_FRAME_RATE) }.unwrap_or_default();
        let (width, height) = ((size >> 32) as u32, size as u32);
        if width > 0 && height > 0 {
            modes.push(Mode {
                index, width, height, subtype,
                fps: (rate >> 32) as f64 / (rate as u32).max(1) as f64,
            });
        }
    }
    modes.sort_by_key(|mode| {
        let format = preference(mode.subtype);
        let size = mode.width.abs_diff(1280) + mode.height.abs_diff(720);
        let fps = ((mode.fps - 30.0).abs() * 1000.0) as u32;
        (format == 3, mode.fps < 24.0, mode.width > 1920 || mode.height > 1080, size, fps, format)
    });
    modes.retain(|mode| preference(mode.subtype) < 3);
    modes
}

fn preference(subtype: GUID) -> u8 {
    match subtype {
        MJPG => 0,
        NV12 | YUY2 => 1,
        RGB24 | RGB32 => 2,
        _ => 3,
    }
}

fn set_rgb_output(reader: &IMFSourceReader) -> WinResult<()> {
    unsafe {
        let output = MFCreateMediaType()?;
        output.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        output.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
        reader.SetCurrentMediaType(VIDEO, None, &output)
    }
}

#[derive(Clone, Copy)]
struct SampleFormat {
    width: u32,
    height: u32,
    subtype: GUID,
    stride: Option<i32>,
}

impl SampleFormat {
    fn read(format: &IMFMediaType) -> Result<Self, String> {
        unsafe {
            let size = format.GetUINT64(&MF_MT_FRAME_SIZE).map_err(|error| error.to_string())?;
            Ok(Self {
                width: (size >> 32) as u32,
                height: size as u32,
                subtype: format.GetGUID(&MF_MT_SUBTYPE).map_err(|error| error.to_string())?,
                stride: format.GetUINT32(&MF_MT_DEFAULT_STRIDE).ok().map(|n| n as i32),
            })
        }
    }
}

fn decode_sample(format: SampleFormat, bytes: &[u8]) -> Result<RgbaImage, String> {
    let SampleFormat { width, height, subtype, stride } = format;
    if width == 0 || height == 0 {
        return Err("Некорректный размер кадра".into());
    }
    let resolution = Resolution::new(width, height);
    if subtype == MJPG {
        return decode_frame(resolution, FrameFormat::MJPEG, bytes);
    }
    let (pixel_size, rows, frame_format) = match subtype {
        NV12 if width % 2 == 0 && height % 2 == 0 => (1, height + height / 2, FrameFormat::NV12),
        YUY2 if width % 2 == 0 => (2, height, FrameFormat::YUYV),
        RGB24 => (3, height, FrameFormat::RAWBGR),
        RGB32 => (4, height, FrameFormat::RAWBGR),
        _ => return Err(format!("Неподдерживаемый формат камеры: {subtype:?}")),
    };
    let row_bytes = width as usize * pixel_size;
    let stride = stride.filter(|stride| *stride != 0).unwrap_or(if pixel_size >= 3 {
        -(row_bytes.next_multiple_of(4) as i32)
    } else {
        row_bytes as i32
    });
    let pitch = stride.unsigned_abs() as usize;
    let rows = rows as usize;
    if pitch < row_bytes || bytes.len() < pitch * (rows - 1) + row_bytes {
        return Err("Камера вернула неполный кадр".into());
    }
    if pixel_size == 4 {
        let mut rgba = Vec::with_capacity(row_bytes * rows);
        for y in 0..rows {
            let offset = if stride < 0 { rows - 1 - y } else { y } * pitch;
            for bgrx in bytes[offset..offset + row_bytes].chunks_exact(4) {
                rgba.extend_from_slice(&[bgrx[2], bgrx[1], bgrx[0], 255]);
            }
        }
        return RgbaImage::from_raw(width, height, rgba).ok_or_else(|| "Некорректный кадр".into());
    }
    if stride > 0 && pitch == row_bytes {
        return decode_frame(resolution, frame_format, &bytes[..row_bytes * rows]);
    }
    let mut packed = Vec::with_capacity(row_bytes * rows);
    for y in 0..rows {
        let offset = if stride < 0 { rows - 1 - y } else { y } * pitch;
        packed.extend_from_slice(&bytes[offset..offset + row_bytes]);
    }
    decode_frame(resolution, frame_format, &packed)
}

pub(super) fn run(capture: &Capture, selected: usize) -> Result<(), String> {
    let _mf = MediaFoundation::start().map_err(|error| format!("Media Foundation: {error}"))?;
    let devices = devices().map_err(|error| error.to_string())?;
    let names = devices.iter().enumerate().map(|(i, device)| device_name(device, i)).collect();
    let selected = capture.devices(names, selected)?;
    let open = || DeviceReader::open(&devices[selected]).map_err(|error| error.to_string());
    let mut reader = open()?;
    let modes = native_modes(reader.reader());
    let mut last_error = String::new();
    let mut failed_modes = Vec::new();
    // Try the system's decoder and native default even if the native list is empty.
    for mode in modes.into_iter().map(CaptureMode::Native).chain([CaptureMode::ConvertedRgb, CaptureMode::Default]) {
        if capture.stopped() {
            return Ok(());
        }
        if let CaptureMode::Native(mode) = mode {
            if failed_modes.len() >= 4 || failed_modes.contains(&(mode.width, mode.height, mode.subtype)) {
                continue;
            }
        }
        let configured = match mode {
            CaptureMode::Native(mode) => unsafe {
                let reader = reader.reader();
                reader.GetNativeMediaType(VIDEO, mode.index)
                    .and_then(|native| reader.SetCurrentMediaType(VIDEO, None, &native))
            },
            CaptureMode::ConvertedRgb => set_rgb_output(reader.reader()),
            CaptureMode::Default => Ok(()),
        };
        if let Err(error) = configured {
            last_error = error.to_string();
            continue;
        }
        match reader.next(capture, Duration::from_secs(3)) {
            Ok(Some(image)) => capture.publish(image),
            Ok(None) => return Ok(()),
            Err(error) => {
                last_error = error;
                if let CaptureMode::Native(mode) = mode {
                    failed_modes.push((mode.width, mode.height, mode.subtype));
                }
                if matches!(mode, CaptureMode::Default) {
                    break;
                }
                drop(reader);
                reader = open()?;
                continue;
            }
        }
        let mut failures = 0;
        while !capture.stopped() {
            match reader.next(capture, Duration::from_secs(3)) {
                Ok(Some(image)) => {
                    failures = 0;
                    capture.publish(image);
                }
                Ok(None) => break,
                Err(error) => {
                    failures += 1;
                    if failures >= 3 {
                        return Err(error);
                    }
                }
            }
        }
        return Ok(());
    }
    Err(last_error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgb_respects_padding_and_bottom_up_stride() {
        let format = SampleFormat {
            width: 1, height: 2, subtype: MFVideoFormat_RGB24, stride: Some(-4),
        };
        let bytes = [255, 0, 0, 17, 0, 0, 255, 42];
        let image = decode_sample(format, &bytes).unwrap();
        assert_eq!(image.get_pixel(0, 0).0, [255, 0, 0, 255]);
        assert_eq!(image.get_pixel(0, 1).0, [0, 0, 255, 255]);
        assert!(decode_sample(format, &bytes[..6]).is_err());
    }
}
