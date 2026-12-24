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
    #[schemars(extend("enum"=["fill","sky","particle","flare","trail","burst","ring","disc","box","waves","ridge","grain","turbine","mercury","radial","polygon","bounce","capsule","ribbon","neon","iris","prism","haze","path","mask","speaker","filaments","embers","horizon","solid","clouds","flock","skyline","rain","lens"]))]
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
        Self{id:String::new(),kind:String::new(),color:"#65B8FF".into(),accent:"#FF8834".into(),x:0.5,y:0.5,size:1.,angle:0.,opacity:1.,width:0.5,speed:1.,form:String::new(),finish:String::new(),environment:vec![],blur:0.,lock_spacing:false,detail:0.5,shutter:0,blend:"normal".into(),nodes:vec![],pose:vec![],brush:0.,invert:false,stroke_only:false,keys:vec![]}
    }
}
impl MotionLayer {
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
        let valid=|p:&str,v:f64|Self::bounds(p).is_some_and(|(a,b)|(a..=b).contains(&v));
        let mut keys=BTreeSet::new();
        (1..=32).contains(&self.id.len()) && self.id.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'-'|b'_'))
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
impl Composition {
    pub fn valid(&self,frames:u64)->bool{
        let mut ids=BTreeSet::new();
        frames>0 && (1..=16).contains(&self.layers.len()) && self.layers.iter().all(|l|l.valid(frames)&&ids.insert(&l.id))
    }
    pub(super) fn trim(&mut self,old:u64,start:u64,duration:u64){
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
            l.keys=keys;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editorial::{Title, MotionScene, put_key};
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
    assert_eq!(&MOTION_KINDS[29..], &["solid", "clouds", "flock", "skyline", "rain", "lens"]);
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
