use anyhow::Result;
use std::{
    io::{self, Write},
    time::{Duration, Instant},
};
use windows_capture::{
    capture::{Context, GraphicsCaptureApiHandler},
    frame::Frame,
    graphics_capture_api::InternalCaptureControl,
    graphics_capture_picker::GraphicsCapturePicker,
    settings::{
        ColorFormat, CursorCaptureSettings, DirtyRegionSettings, DrawBorderSettings,
        MinimumUpdateIntervalSettings, SecondaryWindowSettings, Settings,
    },
};

struct Capture {
    start: Instant,
    last: Option<Instant>,
    scratch: Vec<u8>,
}
impl GraphicsCaptureApiHandler for Capture {
    type Flags = ();
    type Error = Box<dyn std::error::Error + Send + Sync>;
    fn new(_: Context<()>) -> Result<Self, Self::Error> {
        Ok(Self {
            start: Instant::now(),
            last: None,
            scratch: Vec::new(),
        })
    }
    fn on_frame_arrived(
        &mut self,
        frame: &mut Frame,
        _: InternalCaptureControl,
    ) -> Result<(), Self::Error> {
        let now = Instant::now();
        if self
            .last
            .is_some_and(|t| now.duration_since(t) < Duration::from_millis(30))
        {
            return Ok(());
        }
        self.last = Some(now);
        let (w, h) = (frame.width(), frame.height());
        if w == 0 || h == 0 || w > 8192 || h > 8192 || u64::from(w) * u64::from(h) > 33554432 {
            return Err("Unsupported screen dimensions".into());
        }
        let buffer = frame.buffer()?;
        let pixels = buffer.as_nopadding_buffer(&mut self.scratch);
        let mut out = io::stdout().lock();
        out.write_all(&w.to_le_bytes())?;
        out.write_all(&h.to_le_bytes())?;
        out.write_all(&(now.duration_since(self.start).as_micros() as i64).to_le_bytes())?;
        out.write_all(pixels)?;
        out.flush()?;
        Ok(())
    }
}
pub fn run() -> Result<()> {
    if let Some(item) = GraphicsCapturePicker::pick_item()? {
        let settings = Settings::new(
            item,
            CursorCaptureSettings::Default,
            DrawBorderSettings::Default,
            SecondaryWindowSettings::Default,
            MinimumUpdateIntervalSettings::Default,
            DirtyRegionSettings::Default,
            ColorFormat::Bgra8,
            (),
        );
        Capture::start(settings).map_err(|e| anyhow::anyhow!("{e}"))?;
    }
    Ok(())
}
