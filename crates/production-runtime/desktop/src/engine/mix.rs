//! Stereo channel processing at the room's 48 kHz clock. Detector state lives
//! exclusively on the render thread. Disabling both stages is bit transparent.
use super::BLOCK_SAMPLES;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default, rename_all="camelCase",deny_unknown_fields)]
pub struct Fx {
    pub low_cut: bool,
    pub compress: bool,
}

#[derive(Default)]
struct Strip {
    prev: [f32; 2],
    hp: [f32; 2],
    env: f32,
}

impl Strip {
    fn process(&mut self, samples: &mut [f32], fx: Fx) {
        if !fx.low_cut { self.prev = [0.;2]; self.hp = [0.;2]; }
        if !fx.compress { self.env = 0.; }
        for lr in samples.chunks_exact_mut(2) {
            if fx.low_cut {
                for (ch, sample) in lr.iter_mut().enumerate() {
                    // 80 Hz first-order high-pass.
                    self.hp[ch] = 0.989636 * (self.hp[ch] + *sample - self.prev[ch]);
                    self.prev[ch] = *sample;
                    *sample = self.hp[ch];
                }
            }
            if fx.compress {
                // Stereo-linked 3:1 above -12 dBFS, 5 ms attack, 120 ms release.
                let peak = lr[0].abs().max(lr[1].abs());
                self.env += (peak - self.env) * if peak > self.env {0.004158} else {0.0001736};
                if self.env > 0.25118864 {
                    let gain = (0.25118864 / self.env).powf(2./3.);
                    lr[0] *= gain;
                    lr[1] *= gain;
                }
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Rack(BTreeMap<String,Strip>);
impl Rack {
    pub fn configure(&mut self, fx:&BTreeMap<String,Fx>) {
        self.0.retain(|key,_|fx.contains_key(key));
        for key in fx.keys() {
            if !self.0.contains_key(key) { self.0.insert(key.clone(),Strip::default()); }
        }
    }

    pub fn channel(&mut self, fx:&BTreeMap<String,Fx>, id:&str, samples:&mut [f32;BLOCK_SAMPLES],
        cue:Option<&str>, headphones:&mut [f32;BLOCK_SAMPLES]) {
        if let Some(&settings) = fx.get(id) {
            if let Some(strip) = self.0.get_mut(id) { strip.process(samples,settings); }
        }
        if cue == Some(id) {headphones.copy_from_slice(samples);}
    }
}

pub(super) fn peak(levels:&mut [f32;2], pcm:&[f32]) {
    for lr in pcm.chunks_exact(2) {
        levels[0]=levels[0].max(lr[0].abs());
        levels[1]=levels[1].max(lr[1].abs());
    }
}

// Optional local PCM stems in the private demonstration. They enter the
// ordinary strips before processing. No physical microphone is opened.
#[cfg(debug_assertions)]
pub(super) struct Stems([Vec<f32>;3]);
#[cfg(debug_assertions)]
impl Stems {
    pub fn load(root:&std::path::Path, enabled:bool)->Self {
        Self(["microphone","movie","take"].map(|id| {
            if !enabled {return Vec::new();}
            let path=root.join("Inputs").join(format!("{id}.pcm"));
            if std::fs::metadata(&path).map_or(true, |m|m.len()>4_000_000 || m.len()%4!=0) {return Vec::new();}
            std::fs::read(path).unwrap_or_default().chunks_exact(2)
                .map(|b|i16::from_le_bytes([b[0],b[1]]) as f32/32768.).collect()
        }))
    }
    pub fn fill(&self, index:usize, cursor:i64, out:&mut [f32])->bool {
        let samples=&self.0[index];
        if samples.is_empty(){return false;}
        let mut at=cursor.max(0) as usize*2%samples.len();
        for x in out {
            *x=samples[at];
            at+=1;
            if at==samples.len(){at=0;}
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn live_filters_are_stereo_linked_and_bypass_is_transparent() {
        let mut dc=vec![0.4; 4800];
        let mut strip=Strip::default();
        strip.process(&mut dc,Fx::default());
        assert!(dc.iter().all(|x| *x==0.4));
        strip.process(&mut dc,Fx{low_cut:true,compress:false});
        assert!(dc[4798].abs()<0.0001);
        let mut loud=[1.,0.5].repeat(4800);
        strip.process(&mut loud,Fx{low_cut:false,compress:true});
        assert!((0.39..0.41).contains(&loud[9598]));
        assert_eq!(loud[9598],loud[9599]*2.);
    }
    #[test]
    fn local_listen_never_replaces_program() {
        let mut phones=[0.;BLOCK_SAMPLES];
        let mut samples=[0.25;BLOCK_SAMPLES];
        let mut fx=Rack::default();
        fx.channel(&BTreeMap::new(),"movie",&mut samples,Some("camera"),&mut phones);
        assert_eq!(phones[0],0.);
        fx.channel(&BTreeMap::new(),"movie",&mut samples,Some("movie"),&mut phones);
        assert_eq!(phones,samples);
        let mut program=[0.;BLOCK_SAMPLES];
        let mut channel_peak=0.;
        super::super::mix_metered_channel(&mut program,&samples,0.,&mut channel_peak);
        assert!(program.iter().all(|sample| *sample==0.));
        assert_eq!((phones[0],channel_peak),(0.25,0.25));
        let mut meters=[0.;2];
        peak(&mut meters,&[0.25,-0.8,-0.7,0.1]);
        assert_eq!(meters,[0.7,0.8]);
    }
}
