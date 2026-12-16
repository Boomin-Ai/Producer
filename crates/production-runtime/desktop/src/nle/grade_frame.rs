//! A grade gesture changes the filter values, not the input to those filters.
//! Tee that input once per view, keeping FFmpeg's negotiated pixel format.
//! In particular, exposure operates on planar floats, not 8-bit proxy pixels.
use super::*;
use producer_production_contract::editorial::Crop;
use std::{
    fs::File,
    io::{Read, Seek},
    process::Command,
};

#[derive(PartialEq)]
struct Key {
    held: PathBuf,
    crop: Crop,
    fit: bool,
    portrait: bool,
    filters: Vec<String>,
}

pub(super) struct Frame {
    key: Key,
    file: tempfile::NamedTempFile,
    layout: Option<Layout>,
}
struct Layout {
    format: String,
    space: String,
    range: String,
}

#[derive(Default)]
pub(super) struct Cache(Option<Frame>);

impl Cache {
    pub(super) fn prepare(
        &mut self,
        held: &Paths,
        edit: &Edit,
        portrait: bool,
    ) -> Option<&mut Frame> {
        // Dissolves and stacked layers keep the ordinary source-frame path.
        if held.len() != 1 {
            return None;
        }
        let (id, source) = held.first_key_value()?;
        let c = edit.clips.iter().find(|c| c.id == *id)?;
        if c.transform
            .keys
            .iter()
            .any(|k| matches!(k.property.as_str(), "contrast" | "saturation"))
        {
            return None;
        }
        let filters = render::grade(&c.grade)
            .split(',')
            .filter_map(|f| f.split_once('=').map(|(name, _)| name.to_owned()))
            .collect::<Vec<_>>();
        if filters.is_empty() {
            return None;
        }
        let key = Key {
            held: source.clone(),
            portrait,
            fit: c.transform.fit,
            crop: if portrait {
                c.portrait.unwrap_or(c.crop)
            } else {
                c.crop
            },
            filters,
        };
        if self.0.as_ref().is_none_or(|f| f.key != key) {
            self.0 = None;
            self.0 = Some(Frame {
                key,
                file: tempfile::NamedTempFile::new().ok()?,
                layout: None,
            });
        }
        self.0.as_mut()
    }
}

impl Frame {
    pub(super) fn ready(&self) -> bool {
        self.layout.is_some()
    }

    pub(super) fn capture(&self, cmd: &mut Command) {
        cmd.args([
            "-map",
            "[ungraded]",
            "-frames:v",
            "1",
            "-threads",
            "1",
            "-f",
            "rawvideo",
            "-y",
        ])
        .arg(self.file.path());
    }

    // Accept only the exact layouts emitted by the bundled helper. Missing
    // metadata or an interrupted write keeps us on the normal render graph.
    pub(super) fn finish(&mut self, mut log: File) -> Option<()> {
        log.rewind().ok()?;
        let mut info = String::new();
        log.take(65536).read_to_string(&mut info).ok()?;
        let field = |name: &str| {
            info.lines()
                .filter(|l| l.starts_with("[Parsed_showinfo_"))
                .flat_map(str::split_ascii_whitespace)
                .find_map(|t| t.strip_prefix(name))
        };
        let format = field("fmt:")?;
        let space = field("color_space:")?;
        let range = field("color_range:")?;
        if !matches!(space, "gbr" | "bt709" | "bt470bg" | "smpte170m" | "unknown")
            || !matches!(range, "pc" | "tv" | "unknown")
        {
            return None;
        }
        let (w, h) = render::size(self.key.portrait, true);
        let bytes = match format {
            "gbrpf32le" => w * h * 12,
            "rgb24" => w * h * 3,
            "yuv420p" => w * h * 3 / 2,
            _ => return None,
        };
        if self.file.as_file().metadata().ok()?.len() != bytes as u64 {
            return None;
        }
        self.layout = Some(Layout {
            format: format.into(),
            space: space.into(),
            range: range.into(),
        });
        Some(())
    }

    pub(super) fn input(&self, cmd: &mut Command, fps: u32) {
        let layout = self.layout.as_ref().expect("checked grade frame");
        let (w, h) = render::size(self.key.portrait, true);
        cmd.args([
            "-threads",
            "1",
            "-f",
            "rawvideo",
            "-video_size",
            &format!("{w}x{h}"),
            "-framerate",
            &fps.to_string(),
            "-pix_fmt",
            &layout.format,
        ]);
        if !matches!(layout.space.as_str(), "unknown" | "gbr") {
            cmd.args(["-colorspace", &layout.space]);
        }
        if layout.range != "unknown" {
            cmd.args(["-color_range", &layout.range]);
        }
        cmd.arg("-i").arg(self.file.path());
    }
}
