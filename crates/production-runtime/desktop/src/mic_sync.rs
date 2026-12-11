//! Microphone calibration belongs to a physical microphone and camera pair.
//! Delay only the microphone contribution to the program bus.
use crate::engine::Snapshot;
use producer_production_contract::{Content, Node};
use std::collections::BTreeMap;

pub const MAX_MS: u16 = 1000;
pub type Profiles = BTreeMap<String, BTreeMap<String, u16>>;
pub type Routes = BTreeMap<String, (String, u16)>;

impl Snapshot {
    pub fn input_device<'a>(&'a self, source: &str, kind: &str) -> Option<&'a str> {
        if let Some(binding) = self.project.inputs.get(source) {
            if binding.kind != kind { return None; }
            if !binding.device.is_empty() { return Some(&binding.device); }
        } else if source != kind { return None; }
        if source == "camera" && kind == "camera" {
            if let Some(id) = self.captured_camera_id.as_deref() { return Some(id); }
        }
        let devices = if kind == "camera" { &self.cameras } else { &self.microphones };
        devices.as_array()?.iter().find(|d| d["default"] == true)?["id"].as_str()
    }

    pub fn sync_camera(&self) -> Option<&str> {
        let room = &self.project;
        fn camera<'a>(n: &'a Node, snap: &Snapshot, host_only: bool) -> Option<&'a str> {
            if let Content::Source { source, .. } = &n.content {
                if (!host_only || matches!(n.id.as_str(), "host" | "host-camera"))
                    && snap.input_device(source, "camera").is_some() { return Some(source); }
            }
            if n.id == "show-cues" { return None; }
            n.children.iter().find_map(|c| camera(c, snap, host_only))
        }
        let set = room.mounted_set.as_ref().and_then(|id| room.production.sets.get(id))
            .or_else(|| room.room_scenes.get(&room.active_scene).map(|scene| &scene.composition));
        if let Some(set) = set {
            let pair = self.program_layout.as_ref().or(room.mounted_layout.as_ref()).cloned().unwrap_or_default();
            for host_only in [true, false] {
                for layout in [&pair.vertical, &pair.landscape] {
                    if let Some(src) = set.layouts.get(layout).and_then(|l| camera(&l.root, self, host_only)) {
                        return self.input_device(src, "camera");
                    }
                }
            }
        }
        let src = room.lanes.iter().find(|lane| self.input_device(&lane.source, "camera").is_some())?;
        self.input_device(&src.source, "camera")
    }

    pub fn mic_sync_routes(&self) -> Routes {
        let mut result = Routes::new();
        if self.project.mic_sync.is_empty() { return result; }
        let Some(cam) = self.sync_camera() else { return result };
        for lane in &self.project.lanes {
            let Some(mic) = self.input_device(&lane.source, "microphone") else { continue };
            if let Some(&ms) = self.project.mic_sync.get(mic).and_then(|p| p.get(cam)) {
                if (1..=MAX_MS).contains(&ms) { result.insert(lane.source.clone(), (mic.into(), ms)); }
            }
        }
        result
    }
}

#[derive(Default)]
pub struct Delays(BTreeMap<String, Delay>);

struct Delay {
    mic: String,
    samples: Vec<f32>,
    cursor: usize,
    lag_samples: usize,
}

impl Delays {
    pub fn configure(&mut self, routes: Routes) {
        self.0.retain(|key, _| routes.contains_key(key));
        for (key, (mic, ms)) in routes {
            let lag_samples = usize::from(ms.min(MAX_MS)) * 96;
            let delay = self.0.entry(key).or_insert_with(|| Delay {
                mic: mic.clone(),
                samples: vec![0.; usize::from(MAX_MS) * 96],
                cursor: 0,
                lag_samples,
            });
            if delay.mic != mic {
                delay.samples.fill(0.);
                delay.mic = mic;
            }
            delay.lag_samples = lag_samples;
        }
    }

    pub fn clear(&mut self) {
        for delay in self.0.values_mut() { delay.samples.fill(0.); }
    }

    pub fn process(&mut self, source: &str, pcm: &mut [f32], muted: bool) {
        let Some(delay) = self.0.get_mut(source) else { return };
        if muted { pcm.fill(0.); }
        let length = delay.samples.len();
        let mut read = (delay.cursor + length - delay.lag_samples) % length;
        for sample in pcm {
            let incoming = *sample;
            *sample = delay.samples[read];
            delay.samples[delay.cursor] = incoming;
            delay.cursor += 1;
            if delay.cursor == length { delay.cursor = 0; }
            read += 1;
            if read == length { read = 0; }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stepping_the_delay_reuses_the_same_microphone_history() {
        let mut delays = Delays::default();
        let route = |ms| Routes::from([("mic".into(), ("usb".into(), ms))]);
        delays.configure(route(250));
        for _ in 0..30 { delays.process("mic", &mut [0.5; 960], false); }
        delays.configure(route(260));
        let mut block = [0.; 960];
        delays.process("mic", &mut block, false);
        assert_eq!(block, [0.5; 960]);
        delays.configure(Routes::new());
        delays.process("mic", &mut block, false);
        assert_eq!(block, [0.5; 960]);
    }

    #[test]
    fn remembers_a_physical_pair_across_device_changes_and_reload() {
        use crate::model::{InputBinding, RoomProject};
        let tmp = tempfile::tempdir().unwrap();
        let (handle, _, _) = crate::engine::initial_room(tmp.path()).unwrap();
        let mut snap = handle.snapshot();
        let bind = |kind: &str, id: &str| InputBinding { kind: kind.into(), device: id.into(), slot: 0 };
        snap.project.inputs.insert("microphone".into(), bind("microphone", "wave"));
        snap.project.inputs.insert("camera".into(), bind("camera", "mini"));
        snap.project.mic_sync.insert("wave".into(), [("mini".into(), 250)].into());
        let bytes = serde_json::to_vec(&snap.project).unwrap();
        snap.project = serde_json::from_slice::<RoomProject>(&bytes).unwrap();
        let expected = Routes::from([("microphone".into(), ("wave".into(), 250))]);
        assert_eq!(snap.mic_sync_routes(), expected);
        snap.project.inputs.insert("camera".into(), bind("camera", "facetime"));
        assert!(snap.mic_sync_routes().is_empty());
        snap.project.inputs.insert("camera".into(), bind("camera", "mini"));
        snap.project.inputs.insert("microphone".into(), bind("microphone", "built-in"));
        assert!(snap.mic_sync_routes().is_empty());
        snap.project.inputs.insert("microphone".into(), bind("microphone", "wave"));
        assert_eq!(snap.mic_sync_routes(), expected);
    }

    #[test]
    fn delays_only_the_program_mic_by_the_requested_stereo_frames() {
        for ms in [1, 10, 127, 250, 1000] {
            let mut delays = Delays::default();
            delays.configure([("mic".into(), ("device".into(), ms))].into());
            let mut samples = vec![0.; (usize::from(ms) * 48 + 480) * 2];
            samples[..2].copy_from_slice(&[0.5, -0.25]);
            for block in samples.chunks_mut(960) { delays.process("mic", block, false); }
            let i = usize::from(ms) * 96;
            assert!(samples[..i].iter().all(|s| *s == 0.));
            assert_eq!(&samples[i..i+2], &[0.5, -0.25]);
        }
    }
}
