//! Capture stays in the helper. Device discovery also runs on a library worker.
use std::io::{self, Write};
use windows::{
    core::*,
    Win32::{Media::MediaFoundation::*, System::Com::*},
};

// All COM interfaces and buffers below are used on the helper's MTA thread.
pub fn run(wanted: &str) -> Result<()> {
    with_media_foundation(|| unsafe { capture(wanted) })
}

pub struct Device {
    pub id: String,
    pub label: String,
}

pub fn list() -> Result<Vec<Device>> {
    with_media_foundation(|| unsafe {
        devices()?
            .iter()
            .map(|device| {
                Ok(Device {
                    id: string(
                        device,
                        &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK,
                    )?,
                    label: string(device, &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME)?,
                })
            })
            .collect()
    })
}

pub(crate) fn with_media_foundation<T>(run: impl FnOnce() -> Result<T>) -> Result<T> {
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let result = MFStartup(MF_VERSION, MFSTARTUP_FULL).and_then(|_| {
            let result = run();
            let _ = MFShutdown();
            result
        });
        CoUninitialize();
        result
    }
}

unsafe fn string(a: &IMFActivate, key: &GUID) -> Result<String> {
    let mut value = PWSTR::null();
    let mut len = 0;
    unsafe {
        a.GetAllocatedString(key, &mut value, &mut len)?;
        let result = String::from_utf16_lossy(std::slice::from_raw_parts(value.0, len as usize));
        CoTaskMemFree(Some(value.0.cast()));
        Ok(result)
    }
}

fn failure(message: &str) -> Error {
    Error::new(windows::Win32::Foundation::E_FAIL, message)
}

unsafe fn devices() -> Result<Vec<IMFActivate>> {
    unsafe {
        let mut attributes = None;
        MFCreateAttributes(&mut attributes, 2)?;
        let attributes = attributes.unwrap();
        attributes.SetGUID(
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
        )?;
        let mut devices = std::ptr::null_mut();
        let mut count = 0;
        MFEnumDeviceSources(&attributes, &mut devices, &mut count)?;
        let mut owned = Vec::new();
        if !devices.is_null() {
            for item in std::slice::from_raw_parts_mut(devices, count as usize) {
                if let Some(item) = item.take() {
                    owned.push(item);
                }
            }
            CoTaskMemFree(Some(devices.cast()));
        }
        Ok(owned)
    }
}

unsafe fn capture(wanted: &str) -> Result<()> {
    unsafe {
        let owned = devices()?;
        let mut selected = None;
        for device in &owned {
            let name = string(device, &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME)?;

            // Never silently fall back to the Elgato virtual camera.
            let id = string(
                device,
                &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK,
            )?;
            if id.eq_ignore_ascii_case(wanted) || name.eq_ignore_ascii_case(wanted) {
                if selected.is_some() {
                    return Err(failure(
                        "Several cameras have the same name. Select the device in Sources.",
                    ));
                }
                selected = Some(device.clone());
            }
        }

        let device = selected.ok_or_else(|| failure(&format!("Camera not found: {wanted}")))?;
        let source: IMFMediaSource = device.ActivateObject()?;
        let result = read_camera(&source);
        let _ = source.Shutdown();
        let _ = device.ShutdownObject();
        result
    }
}

unsafe fn read_camera(source: &IMFMediaSource) -> Result<()> {
    unsafe {
        let mut attributes = None;
        MFCreateAttributes(&mut attributes, 2)?;
        let attributes = attributes.unwrap();
        attributes.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
        let reader = MFCreateSourceReaderFromMediaSource(source, &attributes)?;
        let stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        let mut choices = Vec::new();
        for i in 0..256 {
            let Ok(kind) = reader.GetNativeMediaType(stream, i) else {
                break;
            };
            let size = kind.GetUINT64(&MF_MT_FRAME_SIZE)?;
            let w = (size >> 32) as u32;
            let h = size as u32;
            let fps = kind
                .GetUINT64(&MF_MT_FRAME_RATE)
                .unwrap_or((30u64 << 32) | 1);
            let rate = (fps >> 32) as f64 / (fps as u32).max(1) as f64;
            if w > 0 && h > 0 && w <= 1280 && h <= 720 && rate <= 30.1 {
                let score =
                    w.abs_diff(1280) + h.abs_diff(720) + ((30.0 - rate).abs() * 100.0) as u32;
                choices.push((score, kind));
            }
        }
        choices.sort_by_key(|c| c.0);
        let native = choices
            .first()
            .ok_or_else(|| failure("No bounded <=720p/30 camera format"))?;
        reader.SetCurrentMediaType(stream, None, &native.1)?;
        let rgb = MFCreateMediaType()?;
        rgb.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        rgb.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
        reader.SetCurrentMediaType(stream, None, &rgb)?;
        let current = reader.GetCurrentMediaType(stream)?;
        let size = current.GetUINT64(&MF_MT_FRAME_SIZE)?;
        let w = (size >> 32) as u32;
        let h = size as u32;
        if w == 0 || h == 0 || w > 1280 || h > 720 {
            return Err(failure("Camera negotiated outside preview bounds"));
        }
        let stride = current.GetUINT32(&MF_MT_DEFAULT_STRIDE).unwrap_or(w * 4) as i32;
        eprintln!("camera: Media Foundation RGB32 {w}x{h}");
        let stdout = io::stdout();
        let mut output = stdout.lock();
        loop {
            let mut sample = None;
            let mut flags = 0;
            let mut timestamp = 0;
            reader.ReadSample(
                stream,
                0,
                None,
                Some(&mut flags),
                Some(&mut timestamp),
                Some(&mut sample),
            )?;
            if flags
                & (MF_SOURCE_READERF_ERROR.0 as u32
                    | MF_SOURCE_READERF_ENDOFSTREAM.0 as u32
                    | MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32)
                != 0
            {
                return Err(failure("Camera stream ended or changed format"));
            }
            let Some(sample) = sample else {
                continue;
            };
            let buffer = sample.ConvertToContiguousBuffer()?;
            let mut packed = vec![0u8; w as usize * h as usize * 4];
            if let Ok(two_d) = buffer.cast::<IMF2DBuffer>() {
                let mut data = std::ptr::null_mut();
                let mut pitch = 0;
                two_d.Lock2D(&mut data, &mut pitch)?;
                // Lock2D guarantees scanline 0 and signed pitch for the negotiated image.
                if pitch.unsigned_abs() < w * 4 {
                    let _ = two_d.Unlock2D();
                    return Err(failure("Invalid camera pitch"));
                }
                for row in 0..h as usize {
                    let input = std::slice::from_raw_parts(
                        data.offset(row as isize * pitch as isize),
                        w as usize * 4,
                    );
                    packed[row * w as usize * 4..(row + 1) * w as usize * 4].copy_from_slice(input);
                }
                two_d.Unlock2D()?;
            } else {
                let mut data = std::ptr::null_mut();
                let mut length = 0;
                buffer.Lock(&mut data, None, Some(&mut length))?;
                let pitch = stride.unsigned_abs() as usize;
                if pitch < w as usize * 4 || (length as usize) < pitch * h as usize {
                    let _ = buffer.Unlock();
                    return Err(failure("Short camera buffer"));
                }
                let input = std::slice::from_raw_parts(data, length as usize);
                for row in 0..h as usize {
                    let from = if stride < 0 {
                        h as usize - 1 - row
                    } else {
                        row
                    } * pitch;
                    packed[row * w as usize * 4..(row + 1) * w as usize * 4]
                        .copy_from_slice(&input[from..from + w as usize * 4]);
                }
                buffer.Unlock()?;
            }
            for pixel in packed.chunks_exact_mut(4) {
                pixel[3] = 255;
            }
            output
                .write_all(&w.to_le_bytes())
                .and_then(|_| output.write_all(&h.to_le_bytes()))
                .and_then(|_| output.write_all(&timestamp.to_le_bytes()))
                .and_then(|_| output.write_all(&packed))
                .map_err(|_| failure("Preview pipe closed"))?;
        }
    }
}
