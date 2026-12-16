//! One MTA worker per prepared HD view. Never open camera originals here.
//! The source reader stays on its owning thread across seeks and playback.
use super::*;
use windows::{
    core::{Interface, GUID, HSTRING},
    Win32::{Media::MediaFoundation::*, System::Com::StructuredStorage::PROPVARIANT},
};

const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
type Reply = std::sync::mpsc::SyncSender<(Vec<u8>, usize, usize)>;
type Request = (u64, Vec<u8>, Reply);

pub(super) struct Handle {
    requests: Option<std::sync::mpsc::SyncSender<Request>>,
    worker: Option<std::thread::JoinHandle<()>>,
    scratch: Vec<u8>,
    last: Option<(u64, usize, usize)>,
    count: u64,
    width: usize,
    height: usize,
}

impl Handle {
    pub(super) fn camera(_: &Path, _: (usize, usize), _: u32) -> Option<Self> {
        None
    }

    pub(super) fn open(path: &Path, (w, h): (usize, usize), count: u64, fps: u32) -> Option<Self> {
        if !matches!((w, h), (1920, 1080) | (1080, 1920))
            || !(1..=120).contains(&fps)
            || count == 0
            || !path.is_absolute()
            || !path.symlink_metadata().ok()?.is_file()
        {
            return None;
        }
        let path = path.to_owned();
        let (tx, rx) = std::sync::mpsc::sync_channel::<Request>(1);
        let (ready, opened) = std::sync::mpsc::sync_channel(1);
        let worker = std::thread::Builder::new()
            .name("Windows HD reader".into())
            .spawn(move || {
                // SAFETY: COM is initialized and torn down on this MTA. Only owned
                // byte buffers and frame indices cross the channel boundary.
                let _ = crate::camera_mf::with_media_foundation(|| unsafe {
                    let url = HSTRING::from(path.as_os_str());
                    // These intra-only previews have no reordered pictures. Avoid
                    // buffering a new group of frames on every drag or seek.
                    let mut attr = None;
                    MFCreateAttributes(&mut attr, 1)?;
                    let Some(attr) = attr else { return Ok(()) };
                    attr.SetUINT32(&MF_LOW_LATENCY, 1)?;
                    let reader = MFCreateSourceReaderFromURL(&url, &attr)?;
                    let media = MFCreateMediaType()?;
                    media.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                    media.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
                    reader.SetCurrentMediaType(VIDEO, None, &media)?;
                    let actual = reader.GetCurrentMediaType(VIDEO)?;
                    if actual.GetUINT64(&MF_MT_FRAME_SIZE)? != ((w as u64) << 32 | h as u64) {
                        return Ok(());
                    }
                    let _ = ready.send(());
                    let mut next = 0;
                    let (mut stride, mut rows) = (w, h);
                    for (at, mut bytes, reply) in rx {
                        if at != next {
                            let time = PROPVARIANT::from((at * 10_000_000 / u64::from(fps)) as i64);
                            reader.SetCurrentPosition(&GUID::zeroed(), &time)?;
                        }
                        // Seek is approximate even for all-IDR files. Only accept
                        // the requested timestamp, never an adjacent frame.
                        let mut found = false;
                        for _ in 0..8 {
                            let (mut flags, mut pts, mut sample) = (0, 0i64, None);
                            reader.ReadSample(
                                VIDEO,
                                0,
                                None,
                                Some(&mut flags),
                                Some(&mut pts),
                                Some(&mut sample),
                            )?;
                            if flags
                                & (MF_SOURCE_READERF_ERROR.0 | MF_SOURCE_READERF_ENDOFSTREAM.0)
                                    as u32
                                != 0
                            {
                                return Ok(());
                            }
                            // The Microsoft decoder reports its negotiated format
                            // on the first sample, including coded padding.
                            if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 {
                                let format = reader.GetCurrentMediaType(VIDEO)?;
                                let size = format.GetUINT64(&MF_MT_FRAME_SIZE)?;
                                stride = (size >> 32) as usize;
                                rows = size as u32 as usize;
                                // Only allow our own origin-aligned H.264 output,
                                // with optional right/bottom macroblock padding.
                                if format.GetGUID(&MF_MT_SUBTYPE)? != MFVideoFormat_NV12
                                    || (stride != w && stride != w.next_multiple_of(16))
                                    || (rows != h && rows != h.next_multiple_of(16))
                                {
                                    return Ok(());
                                }
                            }
                            let Some(sample) = sample else { continue };
                            let index =
                                (i128::from(pts) * i128::from(fps) + 5_000_000) / 10_000_000;
                            if index < i128::from(at) {
                                continue;
                            }
                            if index != i128::from(at) {
                                return Ok(());
                            }
                            bytes.resize(stride * rows * 3 / 2, 0);
                            let buffer = sample.ConvertToContiguousBuffer()?;
                            if let Ok(surface) = buffer.cast::<IMF2DBuffer>() {
                                if surface.GetContiguousLength()? as usize != bytes.len() {
                                    return Ok(());
                                }
                                surface.ContiguousCopyTo(&mut bytes)?;
                            } else {
                                // Non-2D system buffers must already be tightly packed.
                                if buffer.GetCurrentLength()? as usize != bytes.len() {
                                    return Ok(());
                                }
                                let mut ptr = std::ptr::null_mut();
                                buffer.Lock(&mut ptr, None, None)?;
                                std::ptr::copy_nonoverlapping(ptr, bytes.as_mut_ptr(), bytes.len());
                                buffer.Unlock()?;
                            }
                            found = true;
                            break;
                        }
                        if !found || reply.send((bytes, stride, rows)).is_err() {
                            break;
                        }
                        next = at + 1;
                    }
                    Ok(())
                });
            })
            .ok()?;
        opened
            .recv_timeout(std::time::Duration::from_secs(4))
            .ok()?;
        let mut handle = Self {
            last: None,
            requests: Some(tx),
            worker: Some(worker),
            scratch: vec![0; w * h * 3 / 2],
            count,
            width: w,
            height: h,
        };
        // Prime the decoder on the HD preparation worker. Cache the first
        // surface in the existing scratch allocation for instant pause/play.
        handle.fetch(0)?;
        Some(handle)
    }

    fn fetch(&mut self, at: u64) -> Option<(usize, usize)> {
        if let Some((cached, stride, rows)) = self.last.take() {
            if cached == at {
                self.last = Some((cached, stride, rows));
                return Some((stride, rows));
            }
        }
        let (reply, result) = std::sync::mpsc::sync_channel(1);
        self.requests
            .as_ref()?
            .send((at, std::mem::take(&mut self.scratch), reply))
            .ok()?;
        let Ok((frame, stride, rows)) = result.recv_timeout(std::time::Duration::from_secs(2))
        else {
            self.worker.take();
            return None;
        };
        self.scratch = frame;
        self.last = Some((at, stride, rows));
        Some((stride, rows))
    }

    pub(super) fn read(&mut self, at: u64, y: &mut [u8], uv: &mut [u8]) -> bool {
        if at >= self.count
            || at > i64::MAX as u64 / 10_000_000
            || y.len() != self.width * self.height
            || uv.len() != y.len() / 2
        {
            return false;
        }
        let Some((stride, rows)) = self.fetch(at) else {
            return false;
        };
        let frame = &self.scratch;
        let (luma, chroma) = frame.split_at(stride * rows);
        let copy_plane = |src: &[u8], dst: &mut [u8]| {
            if stride == self.width {
                dst.copy_from_slice(&src[..dst.len()]);
            } else {
                for (row, out) in src
                    .chunks_exact(stride)
                    .zip(dst.chunks_exact_mut(self.width))
                {
                    out.copy_from_slice(&row[..self.width]);
                }
            }
        };
        copy_plane(luma, y);
        copy_plane(chroma, uv);
        true
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        self.requests.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
