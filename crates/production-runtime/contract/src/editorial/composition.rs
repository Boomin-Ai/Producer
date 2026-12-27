//! A Motion asset is an ordered, bounded set of drawing operations. It carries
//! no code, filesystem references or live-input permissions. All consumers
//! evaluate the same curves at local frames and shutter sample times.
use super::{creative, Deserialize, JsonSchema, Keyframe, Serialize};
use std::collections::BTreeSet;

/// Cubic control points are absolute coordinates in the anchor's local space.
#[derive(Clone,Copy,Debug,Default,Serialize,Deserialize,PartialEq,JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MotionNode {
    pub x:f64,
    pub y:f64,
    #[serde(skip_serializing_if="Option::is_none")]
    pub incoming:Option<[f64;2]>,
    #[serde(skip_serializing_if="Option::is_none")]
    pub outgoing:Option<[f64;2]>,
}
impl MotionNode {
    pub fn valid(&self)->bool {
        [self.x,self.y].into_iter().chain(self.incoming.into_iter().flatten())
            .chain(self.outgoing.into_iter().flatten()).all(|v|(-4.0..=4.0).contains(&v))
    }
}
fn clean_brush(v:&f64)->bool { *v==0. }
fn shutter_closed(angle:&u16)->bool { *angle==0 }
fn normal_blend(mode:&str)->bool { mode=="normal" }
fn disabled(flag:&bool)->bool { !flag }

pub type MotionKey = Keyframe;
pub const MOTION_KINDS: &[&str] = &[
    "fill","sky","particle","flare","trail","burst","ring","disc","box","waves","ridge","grain","turbine","mercury","radial","polygon","bounce","capsule","ribbon","neon","iris","prism","haze","path","mask","speaker","filaments","embers","horizon","solid","clouds","flock","skyline","rain","lens",
    "lightWheel","shore","spray","atmosphere","dolly","flight","clock","evolution",
];
pub const MOTION_PROPERTIES: &[&str] = &["x","y","size","angle","opacity","width","speed","detail","blur"];

#[derive(Clone,Debug,Default,Serialize,Deserialize,PartialEq,JsonSchema)]
#[serde(deny_unknown_fields,rename_all="camelCase")]
pub struct Composition {
    #[serde(default)]
    pub seed:u32,
    #[schemars(length(min=1,max=16))]
    pub layers:Vec<MotionLayer>,
}

#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,JsonSchema)]
#[serde(deny_unknown_fields,rename_all="camelCase",default)]
pub struct MotionLayer {
    #[schemars(regex(pattern="^[a-zA-Z0-9_-]{1,32}$"))]
    pub id:String,
    #[schemars(extend("enum"=["fill","sky","particle","flare","trail","burst","ring","disc","box","waves","ridge","grain","turbine","mercury","radial","polygon","bounce","capsule","ribbon","neon","iris","prism","haze","path","mask","speaker","filaments","embers","horizon","solid","clouds","flock","skyline","rain","lens","lightWheel","shore","spray","atmosphere","dolly","flight","clock","evolution"]))]
    pub kind:String,
    #[schemars(regex(pattern="^#[0-9a-fA-F]{6}$"))]
    pub color:String,
    #[schemars(regex(pattern="^#[0-9a-fA-F]{6}$"))]
    pub accent:String,
    pub x:f64,
    pub y:f64,
    pub size:f64,
    pub angle:f64,
    pub opacity:f64,
    pub width:f64,
    pub speed:f64,
    /// Integrated travel correction across trims, in speed × frames.
    /// Dividing this by the project fps yields the correction in metres.
    #[serde(skip_serializing_if="clean_brush")]
    pub travel_origin:f64,
    /// Solid mesh or one capital glyph, empty selects a sphere.
    #[serde(skip_serializing_if="String::is_empty")]
    pub form:String,
    #[serde(skip_serializing_if="String::is_empty")]
    pub finish:String,
    /// Optional 4x4 row-major RGB lighting probes for dimensional paths.
    /// Multiple probes are evenly spaced over the clip, including both endpoints.
    #[schemars(length(max=256))]
    #[serde(default,skip_serializing_if="Vec::is_empty")]
    pub environment:Vec<String>,
    #[serde(skip_serializing_if="clean_brush")]
    pub blur:f64,
    /// Author offsets in units of the canvas short edge, preserving aspect.
    #[serde(skip_serializing_if="disabled")]
    pub lock_spacing:bool,
    pub detail:f64,
    #[serde(skip_serializing_if="shutter_closed")]
    #[schemars(range(max=360))]
    pub shutter:u16,
    #[serde(skip_serializing_if="normal_blend")]
    #[schemars(extend("enum"=["normal","screen","multiply","add","difference"]))]
    pub blend:String,
    #[schemars(length(max=32))]
    #[serde(skip_serializing_if="Vec::is_empty")]
    pub nodes:Vec<MotionNode>,
    /// Optional matching Bezier anchors. Detail drives the pose from 0 to 1.
    #[schemars(length(max=32))]
    #[serde(skip_serializing_if="Vec::is_empty")]
    pub pose:Vec<MotionNode>,
    /// Local-space wash and dry fibres for inked paths.
    #[schemars(range(min=0.0,max=1.0))]
    #[serde(skip_serializing_if="clean_brush")]
    pub brush:f64,
    #[serde(skip_serializing_if="disabled")]
    pub invert:bool,
    #[serde(skip_serializing_if="disabled")]
    pub stroke_only:bool,
    #[schemars(length(max=64))]
    #[serde(skip_serializing_if="Vec::is_empty")]
    pub keys:Vec<MotionKey>,
}

impl Default for MotionLayer {
    fn default()->Self {
        Self{id:String::new(),kind:String::new(),color:"#65B8FF".into(),accent:"#FF8834".into(),x:0.5,y:0.5,size:1.,angle:0.,opacity:1.,width:0.5,speed:1.,travel_origin:0.,form:String::new(),finish:String::new(),environment:vec![],blur:0.,lock_spacing:false,detail:0.5,shutter:0,blend:"normal".into(),nodes:vec![],pose:vec![],brush:0.,invert:false,stroke_only:false,keys:vec![]}
    }
}
impl MotionLayer {
    /// One wheel defines a trajectory. The other controls share its clock and
    /// contact point and can be added or removed independently.
    pub const WHEEL_KINDS: [&'static str; 5] = ["lightWheel","shore","spray","atmosphere","dolly"];

    pub fn wheel_properties(kind: &str) -> Option<&'static [&'static str]> {
        Some(match kind {
            "lightWheel" => &["size","width","speed","opacity","detail","blur","x","y"],
            "shore" => &["speed","size","width","detail","opacity","blur"],
            "spray" => &["opacity","size"],
            "atmosphere" => &["detail","opacity","size","width","blur"],
            "dolly" => &["size","width","y","angle","detail"],
            "flight" => &["x", "y", "speed", "angle", "detail", "width", "opacity"],
            "clock" => &["speed"],
            "evolution" => &["detail", "speed", "size", "opacity", "blur", "x", "y"],

            _ => return None,
        })
    }

    /// Reconstruct travel at any subframe without a playback history. Two
    /// Gauss samples exactly integrate each linear, hold, or cubic interval.
    /// Sorting only the speed references also accepts unordered author input.
    pub fn wheel_travel(&self, offset: i64, frame: f64) -> f64 {
        let mut keys = self.keys.iter().filter(|k| k.property=="speed").collect::<Vec<_>>();
        keys.sort_unstable_by_key(|k| k.at);
        let initial = keys.first().map_or(self.speed, |k| k.value);
        let mut distance = self.travel_origin + (offset as f64 + frame)*initial;
        // Before frame zero the initial speed is held constant.
        for pair in keys.windows(2) {
            let (a,b) = (pair[0],pair[1]);
            let left = frame - a.at as f64;
            if left<=0. { break; }
            let span = (b.at-a.at) as f64;
            if span==0. {continue;}
            let half = 0.5 * left.min(span);
            let mid = half/span;
            let shift = mid / 3_f64.sqrt();
            let mean = 0.5 * (a.interpolate(mid-shift) + a.interpolate(mid+shift));
            distance += (b.value-a.value) * (2.*half*mean + (left-span).max(0.));
        }
        distance
    }
    /// Travel is the integral of authored speed against world time. Both
    /// curves are keyed in *timeline* frames. Evaluating one at the other's
    /// elapsed time would misplace authored keys after a freeze or a trim.
    pub fn clocked_travel(&self, clock: Option<&Self>, offset: i64, frame: f64) -> f64 {
        let Some(rate) = clock else { return self.wheel_travel(offset, frame) };
        if !self.keys.iter().any(|k| k.property == "speed") {
            return self.travel_origin + self.speed * rate.wheel_travel(offset, frame);
        }
        let initial = self.sample("speed", 0);
        if frame <= 0. {
            return self.travel_origin + initial * rate.wheel_travel(offset, frame);
        }
        if !rate.keys.iter().any(|k| k.property == "speed") {
            return self.travel_origin + initial * rate.travel_origin
                + rate.speed * (self.wheel_travel(offset, frame) - self.travel_origin);
        }

        fn sorted(l: &MotionLayer) -> Vec<&Keyframe> {
            let mut keys: Vec<_> = l.keys.iter().filter(|k| k.property == "speed").collect();
            keys.sort_unstable_by_key(|k| k.at);
            keys
        }
        let speeds = sorted(self);
        let rates = sorted(rate);
        let value = |keys: &[&Keyframe], at: f64| {
            let i = keys.partition_point(|k| (k.at as f64) <= at);
            if i == 0 { return keys[0].value }
            let a = keys[i-1];
            let Some(b) = keys.get(i) else { return a.value };
            a.value + (b.value-a.value)*a.interpolate((at-a.at as f64)/(b.at-a.at) as f64)
        };
        let velocity = |at| value(&speeds, at) * value(&rates, at);
        // Break at every key from either curve. A product of cubics is degree
        // six, so four Gauss-Legendre samples per interval are exact, even
        // when the last interval ends halfway through an output frame.
        let mut cuts: Vec<_> = speeds.iter().chain(&rates).map(|k| k.at)
            .filter(|&at| at > 0 && (at as f64) < frame).collect();
        cuts.sort_unstable();
        cuts.dedup();
        let mut distance = self.travel_origin + initial * rate.wheel_travel(offset, 0.);
        let mut left = 0.;
        for right in cuts.into_iter().map(|at| at as f64).chain([frame]) {
            let half = (right-left)*0.5;
            let mid = left + half;
            let pair = |x: f64| velocity(mid-half*x) + velocity(mid+half*x);
            distance += half * (0.6521451548625461 * pair(0.3399810435848563)
                             + 0.3478548451374538 * pair(0.8611363115940526));
            left = right;
        }
        distance
    }

    pub const FORMS:[&'static str;9]=["","play","tile","key","heart","ring","star","arrow","triangle"];
    pub const PATH_FINISHES:[&'static str;4]=["","gloss","glass","chrome"];
    pub const FINISHES:[&'static str;3]=["","glass","chrome"];
    pub fn form_index(&self)->Option<usize>{
        if let [v @ b'A'..=b'Z']=self.form.as_bytes(){return Some(10+usize::from(*v-b'A'));}
        Self::FORMS.iter().position(|&form|form==self.form)
    }
    /// Resolve a correspondence-preserving pose. Missing handles are coincident
    /// with their own anchor. Unposed paths borrow their storage unchanged.
    pub fn posed_nodes(&self, amount:f64)->Option<std::borrow::Cow<'_,[MotionNode]>> {
        use std::borrow::Cow;
        if self.pose.is_empty() {return Some(Cow::Borrowed(&self.nodes));}
        if self.nodes.len()!=self.pose.len() || !(0.0..=1.0).contains(&amount) {return None;}
        let mix=|a:f64,b:f64|a+(b-a)*amount;
        Some(Cow::Owned(self.nodes.iter().zip(&self.pose).map(|(a,b)| {
            let handles=|left:Option<[f64;2]>,right:Option<[f64;2]>| {
                if left.is_none() && right.is_none(){return None;}
                let [x,y]=left.unwrap_or([a.x,a.y]);
                let [u,v]=right.unwrap_or([b.x,b.y]);
                Some([mix(x,u),mix(y,v)])
            };
            MotionNode{x:mix(a.x,b.x),y:mix(a.y,b.y),
              incoming:handles(a.incoming,b.incoming),outgoing:handles(a.outgoing,b.outgoing)}
        }).collect()))
    }
    pub fn bounds(property:&str)->Option<(f64,f64)>{
        Some(match property {
            "x"|"y"=>(-1.,2.),
            "size"=>(0.,4.),
            "angle"=>(-3600.,3600.),
            "speed"=>(-10.,10.),
            "opacity"|"width"|"detail"|"blur"=>(0.,1.),
            _=>return None,
        })
    }
    fn base(&self,p:&str)->f64{
        match p {
            "x"=>self.x,"y"=>self.y,"size"=>self.size,"angle"=>self.angle,
            "opacity"=>self.opacity,"width"=>self.width,"speed"=>self.speed,"detail"=>self.detail,"blur"=>self.blur,_=>0.
        }
    }
    pub fn sample(&self,property:&str,at:u64)->f64{
        creative::sample(&self.keys,property,at,self.base(property))
    }
    pub const BLENDS:[&'static str;5]=["normal","screen","multiply","add","difference"];
    pub fn blend_index(&self)->Option<usize>{
        Self::BLENDS.iter().position(|&mode| mode==self.blend)
    }
    pub fn subframe(&self,property:&str,at:u64,offset:f64)->f64 {
        creative::sample_offset(&self.keys,property,at,offset,self.base(property))
    }
    fn valid(&self,frames:u64)->bool {
        let valid=|p:&str,v:f64|Self::bounds(p).is_some_and(|(a,b)|(a..=b).contains(&v))
            && (p!="speed" || match self.kind.as_str() {
                "clock" => (0.0..=4.0).contains(&v),
                "lightWheel"|"evolution" => v>=0.,
                _ => true,
            });
        let mut keys=BTreeSet::new();
        (1..=32).contains(&self.id.len()) && self.id.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'-'|b'_'))
          && (self.travel_origin==0. || (matches!(self.kind.as_str(),"lightWheel"|"clock"|"evolution") && self.travel_origin.abs()<=1.0e9))
          && Self::wheel_properties(&self.kind).is_none_or(|properties| {
              self.shutter == 0 && normal_blend(&self.blend) && !self.lock_spacing
                  && self.keys.iter().all(|k| properties.contains(&k.property.as_str()))
          })
          && (if matches!(self.kind.as_str(),"path"|"mask") {
              (3..=32).contains(&self.nodes.len()) && self.nodes.iter().all(MotionNode::valid)
              && (self.pose.is_empty() || (self.pose.len()==self.nodes.len() && self.pose.iter().all(MotionNode::valid)))
          } else { self.nodes.is_empty() && self.pose.is_empty() })
          && (self.brush==0. || (self.kind=="path" && (0.0..=1.0).contains(&self.brush)))
          && (!self.invert || self.kind=="mask") && (!self.stroke_only || self.kind=="path")
          && match self.kind.as_str() {
              "solid" => self.form_index().is_some() && Self::FINISHES.contains(&self.finish.as_str()),
              "path" => self.form.is_empty() && Self::PATH_FINISHES.contains(&self.finish.as_str())
                   && (self.finish.is_empty() || !self.stroke_only),
              _ => self.form.is_empty() && self.finish.is_empty(),
          }
          && (self.environment.is_empty() || (self.kind=="path" && self.environment.len()<=256
              && self.environment.len()%16==0 && self.environment.iter().all(|c|crate::validate::color(c))))
          && self.shutter<=360 && self.blend_index().is_some()
          && (!matches!(self.kind.as_str(),"mask"|"iris") || normal_blend(&self.blend))
          && MOTION_KINDS.contains(&self.kind.as_str()) && crate::validate::color(&self.color)
          && crate::validate::color(&self.accent) && MOTION_PROPERTIES.iter().all(|p|valid(p,self.base(p)))
          && self.keys.len()<=64 && self.keys.iter().all(|k|k.at<frames && valid(&k.property,k.value)
              && k.valid_easing() && keys.insert((&k.property,k.at)))
    }
}
// Restrict a cubic to a cut rather than restarting its easing at the cut.
// Time handles are fixed at thirds, so endpoint derivatives give the new
// ordinates directly. Keep the editor's 0..999 quantization on serialization.
fn clip_easing(old: &[Keyframe], new: &mut [Keyframe], delta: i128) {
    for i in 0..new.len() {
        let key = &new[i];
        if matches!(key.easing.as_str(), "linear" | "hold") { continue; }
        let Some(next) = new[i+1..].iter().find(|k| k.property == key.property) else { continue };
        let start = key.at as i128 + delta;
        let end = next.at as i128 + delta;
        let points = old.iter().filter(|k| k.property == key.property);
        let Some(left) = points.clone().filter(|k| k.at as i128 <= start).max_by_key(|k| k.at) else { continue };
        let Some(right) = points.filter(|k| k.at as i128 >= end).min_by_key(|k| k.at) else { continue };
        if left.at as i128 == start && right.at as i128 == end { continue; }
        let span = (right.at-left.at) as f64;
        let u = (start-left.at as i128) as f64/span;
        let v = (end-left.at as i128) as f64/span;
        let (a,b) = left.bezier().unwrap_or((0.,1.));
        let slope = |t:f64| (1.-t)*(1.-t)*a + 2.*(1.-t)*t*(b-a) + t*t*(1.-b);
        let range = left.interpolate(v) - left.interpolate(u);
        if range <= f64::EPSILON { continue; }
        let encode = |x:f64| (x.clamp(0.,1.)*999.).round() as u16;
        let first = encode((v-u)*slope(u)/range);
        let last = encode(1.-(v-u)*slope(v)/range);
        new[i].easing = format!("bezier-{first:03}-{last:03}");
    }
}

impl Composition {
    pub fn valid(&self,frames:u64)->bool{
        let mut ids=BTreeSet::new();
        let mut controls = BTreeSet::new();
        frames>0 && (1..=16).contains(&self.layers.len()) && self.layers.iter().all(|l|{
            l.valid(frames) && ids.insert(&l.id)
                && (MotionLayer::wheel_properties(&l.kind).is_none() || controls.insert(l.kind.as_str()))
        }) && (controls.is_empty() || (controls.contains("lightWheel") ^ controls.contains("evolution")))
    }
    pub(super) fn trim(&mut self,old:u64,start:u64,duration:u64,offset:i64){
        // Resolve both origins against the original curves before trimming
        // either layer. In a hold the timeline may advance by many frames
        // while the world advances by none.
        let delta = start as i128 - old as i128;
        let clock = self.layers.iter().find(|l| l.kind=="clock");
        let world = clock.map_or((offset as i128 + delta) as f64,
            |l| l.wheel_travel(offset, delta as f64));
        let distance = self.layers.iter().find(|l| matches!(l.kind.as_str(),"lightWheel"|"evolution"))
            .filter(|l| l.keys.iter().any(|k| k.property=="speed"))
            .map(|l| l.clocked_travel(clock,offset,delta as f64));
        for l in &mut self.layers {
            let end=start.saturating_add(duration);
            let mut keys=vec![];
            for k in &l.keys {
                let at=old.saturating_add(k.at);
                if (start..end).contains(&at){keys.push(Keyframe{at:at-start,..k.clone()});}
            }
            for p in MOTION_PROPERTIES {
                let list=l.keys.iter().filter(|k|k.property==*p);
                if list.clone().next().is_none(){continue}
                for edge in [start,end.saturating_sub(1)] {
                    let at=edge.saturating_sub(old);
                    let prev=list.clone().filter(|k|k.at<at).max_by_key(|k|k.at);
                    let next=list.clone().any(|k|k.at>at);
                    if (prev.is_some() && next || !keys.iter().any(|k|k.property==*p))
                        && !keys.iter().any(|k|k.property==*p&&k.at==edge-start){
                        keys.push(Keyframe{at:edge-start,property:(*p).into(),value:l.sample(p,at),easing:prev.map_or_else(||"linear".into(),|k|k.easing.clone())});
                    }
                }
            }
            keys.sort_by_key(|k|k.at);
            if MotionLayer::wheel_properties(&l.kind).is_some() {
                clip_easing(&l.keys, &mut keys, delta);
            }
            l.keys=keys;
            if l.kind=="clock" {
                l.travel_origin=world-(offset as i128+delta) as f64*l.sample("speed",0);
            } else if matches!(l.kind.as_str(),"lightWheel"|"evolution") {
                if let Some(distance)=distance {
                    l.travel_origin=distance-world*l.sample("speed",0);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editorial::{Title, MotionScene, put_key};
    #[test]
    fn wheel_speed_integrates_each_curve_and_survives_a_cut() {
        let mut wheel = MotionLayer{id:"w".into(),kind:"lightWheel".into(),..Default::default()};
        put_key(&mut wheel.keys, "speed", 0, 1.);
        put_key(&mut wheel.keys, "speed", 30, 3.);
        put_key(&mut wheel.keys, "speed", 60, 0.);
        wheel.keys[1].easing = "hold".into();
        for (ease, area) in [("linear",60.), ("hold",30.), ("ease",60.), ("bezier-000-000",45.)] {
            wheel.keys[0].easing = ease.into();
            assert!((wheel.wheel_travel(0,30.) - area).abs()<1e-9);
            assert!((wheel.wheel_travel(0,30.5) - area - 1.5).abs()<1e-9);
            assert!((wheel.wheel_travel(0,90.) - area - 90.).abs()<1e-9);
        }
        wheel.keys[0].easing = "linear".into();
        wheel.keys.reverse();
        let mut rig = Composition {seed:0, layers:vec![wheel.clone()]};
        rig.trim(0,15,60,0);
        for frame in [15.5, 28., 30., 40., 67.] {
            let before = wheel.wheel_travel(0,frame);
            let after = rig.layers[0].wheel_travel(15,frame-15.);
            assert!((before-after).abs()<1e-9);
        }
    }

    #[test]
    fn clocked_travel_multiplies_both_cubics_and_preserves_partial_trims() {
        let mut actor = MotionLayer {kind:"evolution".into(),id:"machine".into(),..Default::default()};
        let mut clock = MotionLayer {kind:"clock".into(),id:"clock".into(),..Default::default()};
        for layer in [&mut actor, &mut clock] {
            put_key(&mut layer.keys,"speed",0,0.);
            put_key(&mut layer.keys,"speed",60,1.);
            layer.keys[0].easing = "bezier-000-000".into();
            layer.keys.reverse();
        }
        // Integral of (t/60)^6, also exercising a fractional shutter midpoint.
        for frame in [0., 15.5, 30., 59.5, 60.] {
            let traveled = actor.clocked_travel(Some(&clock),0,frame);
            assert!((traveled - 60./7.*(frame/60.).powi(7)).abs() < 1e-10);
        }
        let mut rig = Composition {seed:0,layers:vec![clock.clone(),actor.clone()]};
        rig.trim(0,15,36,0);
        assert!(rig.valid(36));
        for at in [0., 9.5, 15., 25.5, 35.] {
            let before = actor.clocked_travel(Some(&clock),0,at+15.);
            let after = rig.layers[1].clocked_travel(Some(&rig.layers[0]),15,at);
            assert!((before-after).abs() < 0.005, "{before} vs {after}");
        }
    }

    #[test]
    fn held_world_survives_trimming_into_pause_and_repeated_seeks() {
        let mut actor = MotionLayer {kind:"lightWheel".into(),id:"wheel".into(),..Default::default()};
        put_key(&mut actor.keys,"speed",0,1.);
        put_key(&mut actor.keys,"speed",120,3.);
        let mut clock = MotionLayer {kind:"clock".into(),id:"clock".into(),..Default::default()};
        for (at, rate) in [(0,1.), (30,0.), (90,1.)] {
            put_key(&mut clock.keys,"speed",at,rate);
            clock.keys.last_mut().unwrap().easing = "hold".into();
        }
        for at in [35.5, 80., 30., 90.] {
            assert!((actor.clocked_travel(Some(&clock),0,at) - 37.5).abs() < 1e-10);
        }
        assert!((actor.clocked_travel(Some(&clock),0,120.) - 120.).abs() < 1e-10);
        for index in 0..=1 {
            let mut rig = Composition {seed:0,layers:vec![actor.clone(),clock.clone()]};
            rig.layers.swap(index,0);
            rig.trim(0,55,80,0);
            rig.trim(55,67,66,55);
            assert!(rig.valid(66));
            for at in [0., 12.5, 23., 32., 63.5] {
                let before = actor.clocked_travel(Some(&clock),0,at+67.);
                let after = rig.layers[index].clocked_travel(Some(&rig.layers[1-index]),67,at);
                assert!((before-after).abs() < 1e-10, "{before} vs {after}");
            }
        }
    }

    #[test]
    fn wheel_controls_are_unique_keyable_and_bound_to_one_trajectory() {
        assert_eq!(&MOTION_KINDS[35..40], &MotionLayer::WHEEL_KINDS);
        let mut rig = Composition::default();
        for kind in MotionLayer::WHEEL_KINDS {
            let mut layer = MotionLayer {id:kind.into(),kind:kind.into(),..Default::default()};
            for &property in MotionLayer::wheel_properties(kind).unwrap() {
                let value = layer.sample(property, 0);
                put_key(&mut layer.keys, property, 0, value);
                put_key(&mut layer.keys, property, 8, value*0.8);
            }
            rig.layers.push(layer);
            assert!(rig.valid(9));
        }
        let mut copy:Composition=serde_json::from_slice(&serde_json::to_vec(&rig).unwrap()).unwrap();
        assert_eq!(rig,copy);
        for layer in &rig.layers {
            copy.layers.push(MotionLayer{id:"other".into(),..layer.clone()});
            assert!(!copy.valid(9));
            copy.layers.pop();
        }
        copy.layers.remove(0);
        assert!(!copy.valid(9));
        put_key(&mut rig.layers[2].keys, "angle", 1, 0.);
        assert!(!rig.valid(9));
    }
    #[test]
    fn pressure_layers_preserve_shader_ids_and_schema() {
        let kinds = ["speaker", "filaments", "embers", "horizon"];
        assert_eq!(&MOTION_KINDS[25..29], &kinds);
        let schema = serde_json::to_value(schemars::schema_for!(MotionLayer)).unwrap();
        assert_eq!(schema["properties"]["kind"]["enum"], serde_json::json!(MOTION_KINDS));
        for kind in kinds {
            let mut layer = MotionLayer { id: kind.into(), kind: kind.into(), ..Default::default() };
            put_key(&mut layer.keys, "detail", 0, 1.);
            put_key(&mut layer.keys, "detail", 4, 0.);
            assert!(layer.valid(5));
            assert_eq!(layer.sample("detail", 2), 0.5);
            layer.width = 1.01;
            assert!(!layer.valid(5));
        }
    }

    #[test]
    fn shutter_uses_native_curve_easing_and_validates_effects() {
        let mut layer = MotionLayer {
            id: "beam".into(), kind: "box".into(), ..Default::default()
        };
        let plain = serde_json::to_value(&layer).unwrap();
        assert!(plain.get("shutter").is_none() && plain.get("blend").is_none());
        put_key(&mut layer.keys,"x",0,0.);
        put_key(&mut layer.keys,"x",1,1.);
        layer.keys[0].easing = "ease".into();
        assert_eq!(layer.subframe("x",0,-0.25),0.);
        assert_eq!(layer.subframe("x",0,0.25),0.15625);
        assert_eq!(layer.subframe("x",1,-0.25),0.84375);
        assert_eq!(layer.subframe("x",1,0.25),1.);
        layer.keys[0].easing = "hold".into();
        assert_eq!(layer.subframe("x",1,-0.25),0.);
        assert_eq!(layer.sample("x",1),1.);
        layer.blend = "multiply".into();
        layer.shutter = 360;
        assert!(layer.valid(2));
        let json = serde_json::to_string(&layer).unwrap();
        assert_eq!(serde_json::from_str::<MotionLayer>(&json).unwrap(),layer);
        layer.shutter = 361;
        assert!(!layer.valid(2));
        layer.shutter = 90;
        layer.kind = "iris".into();
        assert!(!layer.valid(2));
        layer.blend = "normal".into();
        assert!(layer.valid(2));
        layer.kind = "box".into();
        layer.blend = "unknown".into();
        assert!(!layer.valid(2));
    }

    #[test]
    fn bounded_motion_and_non_destructive_trim() {
        let mut l=MotionLayer{id:"sun".into(),kind:"disc".into(),..Default::default()};
        put_key(&mut l.keys,"x",0,0.);
        put_key(&mut l.keys,"x",100,1.);
        let mut c=Composition{seed:42,layers:vec![l.clone()]};
        assert!(c.valid(101));
        assert!(!c.valid(100));
        c.layers.push(l);
        assert!(!c.valid(101));
        c.layers.pop();
        let mut t=Title{kind:"title".into(),duration:101,start:50,..Default::default()};
        t.style.motion=Some(MotionScene{design:"composition".into(),composition:Some(c),..Default::default()});
        t.trim_to(80,41);
        let s=t.style.motion.as_ref().unwrap();
        assert!(s.valid_for(&t));
        assert_eq!(s.offset,30);
        let layer=&s.composition.as_ref().unwrap().layers[0];
        assert_eq!(layer.sample("x",20),0.5);
        assert_eq!(layer.sample("x",40),0.7);
        assert!(!serde_json::from_str::<Composition>(r#"{"layers":[{"id":"x","kind":"disc","script":"fetch"}]}"#).is_ok());
    }
}

#[test]
fn path_validation_and_roundtrip() {
    let mut layer: MotionLayer=serde_json::from_str(r#"{"id":"kite","kind":"path","nodes":[
        {"x":0,"y":-1,"outgoing":[1,-1]},{"x":1,"y":1},{"x":-1,"y":1}]}"#).unwrap();
    assert!(layer.valid(1));
    let encoded=serde_json::to_string(&layer).unwrap();
    assert_eq!(serde_json::from_str::<MotionLayer>(&encoded).unwrap(),layer);
    layer.invert=true;
    assert!(!layer.valid(1));
    layer.kind="mask".into();
    assert!(layer.valid(1));
    layer.nodes[0].incoming=Some([4.01,0.]);
    assert!(!layer.valid(1));
    layer.nodes[0].incoming=None;
    layer.nodes.pop();
    assert!(!layer.valid(1));
    layer.nodes.resize(33, MotionNode::default());
    assert!(!layer.valid(1));
}

#[cfg(test)]
mod pose_tests {
    use super::*;
    #[test]
    fn paired_handles_and_topology() {
        let mut p=MotionLayer{id:"eye".into(),kind:"path".into(),brush:0.6,
            nodes:vec![MotionNode::default();3],..Default::default()};
        assert!(p.valid(30));
        p.pose=p.nodes.clone();
        p.pose[1].x=1.;
        p.pose[1].outgoing=Some([1.,2.]);
        let v=p.posed_nodes(0.25).unwrap()[1];
        assert_eq!((v.x,v.outgoing),(0.25,Some([0.25,0.5])));
        assert!(p.valid(30));
        p.pose.pop();
        assert!(!p.valid(30) && p.posed_nodes(0.5).is_none());
        p.pose.clear();
        p.brush=1.1;
        assert!(!p.valid(30));
    }
}

#[test]
fn dimensional_motion_abi_and_timeline_roundtrip() {
    assert_eq!(&MOTION_KINDS[29..35], &["solid", "clouds", "flock", "skyline", "rain", "lens"]);
    let mut letter = MotionLayer {
        id: "letter".into(),
        kind: "solid".into(),
        form: "B".into(),
        finish: "chrome".into(),
        lock_spacing: true,
        blur: 0.25,
        ..Default::default()
    };
    assert_eq!(letter.form_index(), Some(11));
    assert!(letter.valid(30));
    let wire = serde_json::to_value(&letter).unwrap();
    assert_eq!(wire["lockSpacing"], true);
    assert_eq!(serde_json::from_value::<MotionLayer>(wire).unwrap(), letter);
    for invalid in ["two", "a", "é", "2"] {
        letter.form = invalid.into();
        assert!(!letter.valid(30));
    }
    letter.form = "play".into();
    letter.finish = "unknown".into();
    assert!(!letter.valid(30));
    letter.finish.clear();
    letter.kind = "clouds".into();
    assert!(!letter.valid(30));
    letter.form.clear();
    letter.blur = 1.1;
    assert!(!letter.valid(30));
    letter.blur = 0.0;
    assert!(letter.valid(30));
}

#[test]
fn dimensional_paths_accept_only_complete_lighting_probes() {
    let mut glyph = MotionLayer {
        id: "counter".into(),
        kind: "path".into(),
        nodes: vec![MotionNode::default(); 3],
        ..Default::default()
    };
    let flat = serde_json::to_value(&glyph).unwrap();
    assert!(flat.get("environment").is_none());
    assert!(serde_json::from_value::<MotionLayer>(flat).unwrap().valid(30));
    glyph.environment = vec!["#146DA0".into(); 32];
    for finish in MotionLayer::PATH_FINISHES {
        glyph.finish = finish.into();
        assert!(glyph.valid(30));
        let data = serde_json::to_vec(&glyph).unwrap();
        let restored: MotionLayer = serde_json::from_slice(&data).unwrap();
        assert_eq!(restored.environment, glyph.environment);
        assert_eq!(restored.finish, glyph.finish);
    }
    glyph.stroke_only = true;
    assert!(!glyph.valid(30));
    glyph.stroke_only = false;
    glyph.environment.pop();
    assert!(!glyph.valid(30));
    glyph.environment.push("invalid".into());
    assert!(!glyph.valid(30));
    glyph.environment = vec!["#ffffff".into(); 272];
    assert!(!glyph.valid(30));
    glyph.kind = "solid".into();
    glyph.nodes.clear();
    glyph.environment.truncate(16);
    assert!(!glyph.valid(30));
}
