//! A sampled Motion pass. Both the Program and editorial backends use this
//! exact ABI. Projects supply numbers and colors, never executable shaders.
use anyhow::{Context,Result,ensure};
use producer_production_contract::editorial::{Title,MOTION_KINDS};
use std::ffi::{CStr,c_char};

pub(crate) const SOURCE:&CStr=unsafe {CStr::from_bytes_with_nul_unchecked(concat!(include_str!("../../native/motion_compositor.metal"),"\0").as_bytes())};
unsafe extern "C" {
    fn producer_motion_render(msl:*const c_char,w:u32,h:u32,seed:u32,time:f32,layers:*const f32,count:u32,out:*mut u8)->i32;
    fn producer_motion_prepare_live(msl:*const c_char)->i32;
    fn producer_motion_has_gpu()->i32;
}
pub(crate) fn prepare_live()->Result<()> {
    ensure!(unsafe{producer_motion_prepare_live(SOURCE.as_ptr())}==1,"This Mac could not prepare the live Motion pipeline");
    Ok(())
}

#[repr(C)]
pub(crate) struct Frame {
    pub seed:u32,
    pub seconds:f32,
    pub count:u32,
    pub layers:[[f32;164];16],
}

fn rgb(s:&str)->Result<[f32;3]> {
    let value=u32::from_str_radix(s.strip_prefix('#').context("Missing color")?,16)?;
    Ok([((value>>16)&255) as f32/255.,((value>>8)&255) as f32/255.,(value&255) as f32/255.])
}

// The first sixteen scalars keep their existing meaning. Slots 16..20
// carry geometry and effect metadata, 20..148 hold up to 64 XY pairs.
// Share spare segments across cubic edges, always retaining every anchor.
fn pack_path(row:&mut [f32;164],layer:&producer_production_contract::editorial::MotionLayer,phase:f64)->Result<()> {
    let nodes=layer.posed_nodes(row[8] as f64).context("Invalid path pose")?;
    if !layer.pose.is_empty(){row[8]=0.;}
    // Paths do not use a procedural clock. Send local dry-brush
    // amount in its place, preserving the fixed 164-scalar ABI.
    let sculpted=layer.kind=="path" && !layer.finish.is_empty();
    if layer.kind=="path" && !sculpted {row[7]=layer.brush as f32;}
    // Keep the same GPU stride and shutter samples. The last eight vertex slots
    // of a dimensional path carry sixteen exact 24-bit colors.
    let budget=if sculpted {56} else {64};
    ensure!((3..=32).contains(&nodes.len()) && nodes.iter().all(|n|n.valid()), "Invalid path nodes");
    let edges=||nodes.iter().zip(nodes.iter().cycle().skip(1));
    let curves=edges().filter(|(a,b)|a.outgoing.is_some()||b.incoming.is_some()).count();
    let steps=(1+(budget-nodes.len())/curves.max(1)).min(32);
    let mut count=0;
    for (a,b) in edges(){
        let n=if a.outgoing.is_some()||b.incoming.is_some(){steps}else{1};
        let start=[a.x,a.y];
        let end=[b.x,b.y];
        let c=a.outgoing.unwrap_or(start);
        let d=b.incoming.unwrap_or(end);
        for j in 0..n {
            let t=j as f64/n as f64;
            let u=1.-t;
            for axis in 0..2 {
                row[20+count*2+axis]=(u*u*u*start[axis]+3.*u*u*t*c[axis]+3.*u*t*t*d[axis]+t*t*t*end[axis]) as f32;
            }
            count+=1;
        }
    }
    row[16]=count as f32;
    row[17]=if layer.invert||layer.stroke_only {1.} else {0.};
    if sculpted {
        row[17]=match layer.finish.as_str() {
            "gloss"=>2., "glass"=>3., "chrome"=>4., _=>anyhow::bail!("Invalid path finish"),
        };
        if !layer.pose.is_empty() {row[8]=0.5;}
        let maps=&layer.environment;
        ensure!(maps.len()%16==0 && maps.len()<=256,"Invalid path lighting");
        let last=(maps.len()/16).saturating_sub(1);
        let position=phase.clamp(0.,1.)*last as f64;
        let a=position.floor() as usize;
        let b=(a+1).min(last);
        let t=position.fract() as f32;
        for j in 0..16 {
            let rgb24=if maps.is_empty() {
                [0x719fd7u32,0xe1f6ff,0x74879d,0x302e49][j/4]
            } else {
                let c=rgb(&maps[16*a+j])?;
                let d=rgb(&maps[16*b+j])?;
                (0..3).fold(0u32,|acc,i| (acc<<8) | ((c[i]+(d[i]-c[i])*t)*255.).round() as u32)
            };
            row[132+j]=rgb24 as f32;
        }
    }
    Ok(())
}

impl Frame {
    /// Fold another active cue into the same live draw, preserving its local
    /// time and seed. This keeps the 164-float row and all 64 path vertices.
    /// The native materializer decodes extended rows before dispatch to Metal.
    pub(crate) fn overlay(&mut self, other: &Self) -> Result<()> {
        let start = self.count as usize;
        let end = start + other.count as usize;
        ensure!(end <= self.layers.len(), "Too many simultaneous Motion layers");
        for (dst, src) in self.layers[start..end].iter_mut().zip(&other.layers) {
            *dst = *src;
            // Slot 15 normally stores a layer index (0..15). Mark a resolved
            // seed with bit 16, with its upper half above the shutter flag.
            let seed = other.seed.wrapping_add((src[15] as u32).wrapping_mul(0x7f4a7c15));
            dst[15] = (65536 + (seed & 65535)) as f32;
            dst[18] += ((seed >> 16) << 1) as f32;
            // Paths and masks have no procedural clock and own slots 20..148.
            if !matches!(src[0] as u32, 23 | 24) {
                dst[23] = other.seconds;
            }
        }
        self.count = end as u32;
        Ok(())
    }

    pub fn sample(title:&Title,fps:u32,local:u64,w:u32,h:u32)->Result<Self>{
        ensure!(fps>0 && local<title.duration && w>0 && h>0,"Frame outside composition");
        let scene=title.style.motion.as_ref().context("Select a Motion composition")?;
        let c=scene.composition.as_ref().context("Missing composition")?;
        ensure!((1..=16).contains(&c.layers.len()),"Invalid layer count");
        let t=title.projected(h>w);
        let pose=crate::nle::MotionPlan::new(&t.style.animation,t.duration);
        let scale=t.sample("size",local)/0.1;
        let sx=(1.+pose.width.value(local))*scale;
        let sy=(1.+pose.height.value(local))*scale;
        let turn=pose.angle.value(local);
        let (sin,cos)=turn.to_radians().sin_cos();
        let opacity=(t.sample("opacity",local)*(1.+pose.opacity.value(local))).clamp(0.,1.);
        // The contact pass integrates at the frame midpoint. Keep the source
        // offset in frame space so a trim and a seek reconstruct the same spray.
        let midpoint = if c.layers.iter().any(|l| matches!(l.kind.as_str(),"lightWheel"|"evolution")) {0.5} else {0.};
        // Timeline keys can still move the camera when scene time is stationary.
        // Integrate in frame units so forward playback and direct seeks agree.
        let clock = c.layers.iter().find(|l| l.kind=="clock");
        let elapsed = local as f64 + midpoint;
        let world = clock.map_or(scene.offset as f64 + elapsed,
            |rate| rate.wheel_travel(scene.offset,elapsed)).max(0.);
        let seconds = (world / fps as f64) as f32;
        // Camera, transformation and material keys always live at their
        // editable timeline positions, even on a still world.
        let mut f=Self{seed:c.seed,seconds,count:c.layers.len() as u32,layers:[[0.;164];16]};
        for (i,l) in c.layers.iter().enumerate(){
            let actor = matches!(l.kind.as_str(),"lightWheel"|"evolution");
            let v=|p| l.sample(p,local);
            let transform=|offset:f64|{
                let sample=|name|l.subframe(name,local,offset);
                let (span_x,span_y)=if l.lock_spacing {(w.min(h),w.min(h))}else{(w,h)};
                let dx=(sample("x")-0.5)*span_x as f64*sx;
                let dy=(sample("y")-0.5)*span_y as f64*sy;
                let x=t.sample("x",local)+pose.x.value(local)+(dx*cos-dy*sin)/w as f64;
                let y=t.sample("y",local)+pose.y.value(local)+(dx*sin+dy*cos)/h as f64;
                [x as f32,y as f32,(sample("size")*sx.abs()) as f32,(sample("angle")+turn) as f32]
            };
            let index=MOTION_KINDS.iter().position(|p|*p==l.kind).context("Unrecognized drawing primitive")?;
            // The native pipeline mask has 32 slots. The particle and environment
            // kernels share slot 31, distinguished by the otherwise unused form.
            let variant = match l.kind.as_str() {
                "skyline" => 1., "rain" => 2., "lens" => 3.,
                "lightWheel" => 4., "shore" => 5., "spray" => 6., "atmosphere" => 7., "dolly" => 8., "flight" => 9., "clock" => 10., "evolution" => 11.,
                _ => 0.,
            };
            // Shore, spray, lighting and camera store physical controls, not
            // screen poses. A portrait reframe must not change the material.
            let auxiliary = variant >= 5. && !actor;
            let center=if auxiliary {
                ["x","y","size","angle"].map(|p|v(p) as f32)
            } else {transform(0.)};
            let [x,y,size,angle]=center;
            let width=if auxiliary {v("width")} else {v("width")*(sy.abs()/sx.abs().max(0.00001))};
            let alpha=if variant>=4. {v("opacity")} else {v("opacity")*opacity};
            let index = if variant > 0. {31} else {index};
            let [r,g,b]=rgb(&l.color)?;
            let [a,d,e]=rgb(&l.accent)?;
            f.layers[i][..16].copy_from_slice(&[index as f32,x,y,size,angle,
              alpha as f32,width.clamp(0.,1.) as f32,v("speed") as f32,v("detail") as f32,
              r,g,b,a,d,e,i as f32]);
            let row=&mut f.layers[i];
            if actor {
                row[3]=(v("size")*sx.abs()) as f32;
                // Scene opacity is distinct from emissive intensity. Keep the
                // source composition span so stacked scenes never share knobs.
                row[26]=1.-opacity as f32;
                row[27]=i as f32;
                row[28]=c.layers.len() as f32;
            }
            if actor && (clock.is_some() || l.travel_origin!=0. || l.keys.iter().any(|k|k.property=="speed")) {
                let distance=l.clocked_travel(clock,scene.offset,elapsed);
                row[24]=if seconds>0. { (distance/fps as f64).max(0.) as f32 } else {0.};
                row[25]=1.;
            }
            if variant > 0. {
                row[20]=variant;
                row[22]=v("blur") as f32;
            } else if matches!(l.kind.as_str(),"solid"|"clouds"|"flock") {
                // The path payload is free on dimensional layers.
                row[20]=l.form_index().context("Unknown solid form")? as f32;
                row[21]=producer_production_contract::editorial::MotionLayer::FINISHES.iter()
                    .position(|&k|k==l.finish).context("Unknown surface")? as f32;
                row[22]=v("blur") as f32;
            }
            row[19]=l.blend_index().context("Invalid layer blend mode")? as f32;
            if l.shutter>0 && !l.keys.is_empty() {
                // Four midpoint samples centred on the selected frame.
                // Hold the parent and procedural clock fixed. Static holds
                // still take the one-sample path, including at trim edges.
                ensure!(l.shutter<=360,"Invalid shutter angle");
                for (j,phase) in [-3.,-1.,1.,3.].into_iter().enumerate() {
                    let pose=transform(phase*f64::from(l.shutter)/2880.);
                    if pose!=center { row[18]=1.; }
                    row[148+j*4..152+j*4].copy_from_slice(&pose);
                }
            }
            if matches!(l.kind.as_str(),"path"|"mask") {
                pack_path(&mut f.layers[i],l,local as f64/title.duration.saturating_sub(1).max(1) as f64)?;
            }
        }
        Ok(f)
    }
    pub fn pixels(&self,w:u32,h:u32)->Result<image::RgbaImage> {
        ensure!((1..=4096).contains(&w)&&(1..=4096).contains(&h),"Invalid Motion dimensions");
        let mut img=image::RgbaImage::new(w,h);
        // C borrows the fixed-count uniform block and writes exactly w*h*4
        // bytes to this uniquely owned buffer before returning.
        ensure!(unsafe{producer_motion_render(SOURCE.as_ptr(),w,h,self.seed,self.seconds,self.layers.as_ptr().cast(),self.count,img.as_mut_ptr())}==1,"Motion could not render this frame");
        Ok(img)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn flight_animates_on_a_frozen_world_and_cuts_seek_in_both_formats() -> Result<()> {
        use producer_production_contract::editorial::{put_key, Composition, MotionLayer, MotionScene};
        let mut layers = ["evolution", "clock", "flight"].map(|kind| MotionLayer {
            id: kind.into(), kind: kind.into(), ..Default::default()
        });
        for (at, rate) in [(0,1.), (30,0.), (90,1.)] {
            put_key(&mut layers[1].keys,"speed",at,rate);
            layers[1].keys.last_mut().unwrap().easing = "hold".into();
        }
        put_key(&mut layers[0].keys,"speed",0,1.);
        put_key(&mut layers[0].keys,"speed",120,3.);
        put_key(&mut layers[0].keys,"detail",0,0.);
        put_key(&mut layers[0].keys,"detail",120,1.);
        put_key(&mut layers[2].keys,"angle",0,0.);
        put_key(&mut layers[2].keys,"angle",120,180.);
        let mut title = Title {
            kind:"title".into(), text:"Flight".into(), duration:180,
            x:0.5, y:0.5, size:0.1, ..Default::default()
        };
        title.style.motion = Some(MotionScene {
            design:"composition".into(),
            composition:Some(Composition {seed:7,layers:layers.to_vec()}),
            ..Default::default()
        });
        let mut cut = title.clone();
        cut.trim_to(45,135);
        for (w,h) in [(1920,1080),(1080,1920)] {
            let still = Frame::sample(&title,30,60,w,h)?;
            assert_eq!(still.seconds,1.);
            assert_eq!(still.layers[0][24],1.25);
            assert_eq!(still.layers[0][8],0.5);
            assert_eq!(still.layers[2][4],90.);
            let earlier = Frame::sample(&title,30,30,w,h)?;
            assert_eq!(still.seconds,earlier.seconds);
            assert_eq!(still.layers[0][24],earlier.layers[0][24]);
            assert_ne!(still.layers[2][4],earlier.layers[2][4]);
            for at in [60,119,45,89,91,90] {
                let expected = Frame::sample(&title,30,at,w,h)?;
                let actual = Frame::sample(&cut,30,at-45,w,h)?;
                assert_eq!(expected.seconds, actual.seconds);
                assert_eq!(expected.layers, actual.layers);
            }
        }
        Ok(())
    }

    #[test]
    fn wheel_keyframes_project_one_clock_and_keep_shared_materials() -> Result<()> {
        use producer_production_contract::editorial::{
            put_key, Composition, MotionLayer, MotionScene, TitlePlacement,
        };
        let mut layers = MotionLayer::WHEEL_KINDS.map(|kind| MotionLayer {
            id: kind.into(), kind: kind.into(), ..Default::default()
        });
        layers[0].size = 0.5;
        layers[0].speed = 2.9;
        layers[0].color = "#FF6110".into();
        layers[1].speed = 5.8;
        put_key(&mut layers[0].keys,"speed",0,1.);
        put_key(&mut layers[0].keys,"speed",60,3.);
        put_key(&mut layers[1].keys,"detail",0,0.);
        put_key(&mut layers[1].keys,"detail",60,1.);
        put_key(&mut layers[4].keys,"angle",0,-45.);
        put_key(&mut layers[4].keys,"angle",60,45.);
        let mut title = Title {
            kind:"title".into(), text:"Light Wheel".into(), duration:570,
            x:0.5, y:0.5, size:0.1, ..Default::default()
        };
        title.style.motion = Some(MotionScene {
            design:"composition".into(),
            composition: Some(Composition {seed:7,layers:layers.to_vec()}),
            ..Default::default()
        });
        title.style.portrait = Some(TitlePlacement {x:0.4,y:0.6,size:0.08});
        let wide = Frame::sample(&title,30,15,1920,1080)?;
        let tall = Frame::sample(&title,30,15,1080,1920)?;
        assert_eq!(wide.seconds, 15.5_f32/30.);
        assert_eq!(wide.seconds,tall.seconds);
        assert_eq!(wide.count,5);
        for i in 0..5 {
            assert_eq!(wide.layers[i][0],31.);
            assert_eq!(wide.layers[i][20],(i+4) as f32);
        }
        assert_eq!(&wide.layers[0][1..4], &[0.5,0.5,0.5]);
        assert_eq!(&tall.layers[0][1..4], &[0.4,0.6,0.4]);
        assert_eq!(wide.layers[0][25],1.);
        assert_eq!(wide.layers[0][24],tall.layers[0][24]);
        assert!((wide.layers[0][24]-(15.5+15.5*15.5/60.)/30.).abs()<1e-6);
        assert_eq!(&wide.layers[1..5], &tall.layers[1..5]);
        assert_eq!(wide.layers[1][7],5.8);
        assert_eq!(wide.layers[1][8],0.25);
        assert_eq!(wide.layers[4][4],-22.5);
        title.trim_to(10,560);
        let trimmed = Frame::sample(&title,30,5,1920,1080)?;
        assert_eq!(wide.seconds,trimmed.seconds);
        assert_eq!(wide.layers,trimmed.layers);
        Ok(())
    }

    #[test]
    #[ignore = "Requires access to a Metal device"]
    fn motion_metal_pipeline_availability() -> Result<()> {
        unsafe extern "C" {
            fn producer_motion_kernels_ready() -> i32;
        }
        prepare_live()?;
        // SAFETY: this only reads the initialized native pipeline state.
        assert_eq!(unsafe { producer_motion_kernels_ready() }, 1);
        Ok(())
    }

    #[test]
    fn motion_specializations_match_general_pass() -> Result<()> {
        let make = |kind: f32| { let mut row=[0.;164]; row[..16].copy_from_slice(&[kind,0.5,0.5,0.28,0.,1.,0.5,1.,0.6,
                                0.72,0.3,0.1,0.2,0.3,0.96,0.]); row };
        for (w,h) in [(160,90),(90,160),(192,108)] {
            for (kinds, extra) in [([1.,2.,4.,4.,11.],7.),([0.,7.,10.,9.,11.],2.),
                                   ([6.,7.,8.,15.,17.],2.), ([18.,19.,21.,22.,20.],2.)] {
                let mut f=Frame{seed:73,seconds:0.6,count:5,layers:[[0.;164];16]};
                for (i, kind) in kinds.into_iter().enumerate() {
                    f.layers[i]=make(kind);
                    f.layers[i][15]=i as f32;
                }
                if kinds[0]==6. || kinds[0]==18. {
                    // Rotated shapes crossing tile edges, one partially off-screen.
                    for i in 0..5 {
                        f.layers[i][1]=i as f32*0.26;
                        f.layers[i][4]=35.;
                        f.layers[i][3]=0.12;
                    }
                } else { f.layers[0][3]=1.; }
                f.layers[0][7]=0.;
                f.layers[4][5]=0.1;
                // Render first with a visible operation whose extent is
                // off-canvas. It forces the general pass and warms the sky.
                f.layers[5]=make(extra);
                f.layers[5][1]=-2.;
                f.count=6;
                let reference=f.pixels(w,h)?;
                f.layers[5][5]=0.;
                let optimized=f.pixels(w,h)?;
                assert!(optimized.as_raw().iter().zip(reference.as_raw())
                    .all(|(a,b)| a.abs_diff(*b)<=1));
            }
        }
        Ok(())
    }

    #[test]
    fn design_layers_preserve_geometry_and_seek() -> Result<()> {
        for (w,h) in [(200,120),(120,200)] {
            let (x,y)=(w/2,h/2);
            let mut f=Frame{seed:0,seconds:0.,count:1,layers:[[0.;164];16]};
            f.layers[0][..16].copy_from_slice(&[14.,0.5,0.5,0.25,0.,1.,0.5,1.,0.2,1.,0.,0.,0.,0.,1.,0.]);
            let radial=f.pixels(w,h)?;
            assert_eq!(radial.get_pixel(x,y).0,[255,0,0,255]);
            assert_eq!(radial.get_pixel(x,y+20).0,[0,0,255,255]);
            f.layers[0][0]=15.;
            let outline=f.pixels(w,h)?;
            assert_eq!(outline.get_pixel(x,y)[3],0);
            assert_eq!(outline.get_pixel(x,y-21)[3],255);
            f.layers[0][0]=16.;
            let impact=f.pixels(w,h)?;
            assert_eq!(impact.get_pixel(x,y-10)[3],255);
            f.seconds=0.5;
            let apex=f.pixels(w,h)?;
            assert_eq!(apex.get_pixel(x,y-10)[3],0);
            assert_eq!(apex.get_pixel(x,y-45)[3],255);
            f.seconds=0.;
            assert_eq!(impact,f.pixels(w,h)?);
            f.layers[0][0]=17.;
            f.layers[0][8]=1.;
            let pill=f.pixels(w,h)?;
            assert_eq!(pill.get_pixel(x+25,y)[3],255);
            assert_eq!(pill.get_pixel(x+25,y+14)[3],0);
        }
        Ok(())
    }

    #[test]
    fn optical_layers_preserve_alpha_and_trim_in_both_directions() -> Result<()> {
        assert_eq!(&MOTION_KINDS[18..23], &["ribbon","neon","iris","prism","haze"]);
        for (w,h) in [(241,161),(161,241)] {
            let (x,y)=(w/2,h/2);
            let mut f=Frame{seed:0,seconds:0.,count:1,layers:[[0.;164];16]};
            f.layers[0][..16].copy_from_slice(&[18.,0.5,0.5,0.25,0.,1.,0.1,0.,0.4,1.,0.,0.,0.,0.,1.,0.]);
            let trim=f.pixels(w,h)?;
            assert_eq!(trim.get_pixel(x+40,y)[3],0);
            assert_eq!(trim.get_pixel(x-40,y)[3],255);
            f.layers[0][8]=1.;
            assert_eq!(f.pixels(w,h)?.get_pixel(x+40,y)[3],255);
            f.layers[0][0]=19.;
            let neon=f.pixels(w,h)?;
            assert_eq!(neon.get_pixel(x,y)[3],255);
            assert!((1..255).contains(&neon.get_pixel(x,y+9)[3]));
            f.layers[0][0]=21.;
            f.layers[0][6]=1.;
            f.layers[0][7]=1.;
            let cone=f.pixels(w,h)?;
            f.seconds=0.125;
            assert_ne!(cone,f.pixels(w,h)?);
            f.seconds=0.;
            assert_eq!(cone,f.pixels(w,h)?);
            f.layers[0][0]=22.;
            let soft=f.pixels(w,h)?;
            assert!((1..255).contains(&soft.get_pixel(x+20,y)[3]));
            assert_eq!(soft.get_pixel(x+55,y)[3],0);
            f.layers[0][0]=0.;
            f.layers[1][..16].copy_from_slice(&[20.,0.5,0.5,0.25,0.,1.,1.,0.,0.,0.,0.,0.,0.,0.,0.,1.]);
            f.count=2;
            let masked=f.pixels(w,h)?;
            assert_eq!(masked.get_pixel(x,y)[3],255);
            assert_eq!(masked.get_pixel(x+55,y)[3],0);
            f.layers[1][3]=0.;
            assert!(f.pixels(w,h)?.pixels().all(|p|p[3]==0));
            f.layers[1][5]=0.;
            assert!(f.pixels(w,h)?.pixels().all(|p|p[3]==255));
        }
        Ok(())
    }

    #[test]
    fn machine_primitives_seek_and_cover_both_formats() -> Result<()> {
        for (w,h) in [(320,180),(180,320)] {
            let mut f = Frame { seed:7, seconds:0., count:1, layers:[[0.;164];16] };
            f.layers[0][..16].copy_from_slice(&[12.,0.5,0.5,0.43,0.,1.,0.22,0.12,0.6,0.6,0.7,0.9,1.,0.3,0.,0.]);
            let start = f.pixels(w,h)?;
            assert_eq!(start.get_pixel(w/2,h/2)[3],0);
            assert_eq!(start.get_pixel(w/2+65,h/2)[3],255);
            f.seconds = 0.1;
            assert_ne!(start,f.pixels(w,h)?);
            f.seconds = 0.;
            assert_eq!(start,f.pixels(w,h)?);
            f.layers[0][0] = 13.;
            f.layers[0][4] = 35.;
            for (progress,alpha) in [(0.,0),(1.,255)] {
                f.layers[0][6] = progress;
                assert!(f.pixels(w,h)?.pixels().all(|p|p[3]==alpha));
            }
        }
        Ok(())
    }

    #[test]
    fn shutter_samples_transform_curves_and_preserves_alpha() -> Result<()> {
        let t: Title = serde_json::from_value(serde_json::json!({
            "kind":"title", "text":"Sweep", "id":"sweep", "x":0.5, "y":0.5,
            "size":0.1, "start":0, "duration":12,
            "style":{"motion":{"design":"composition","composition":{"layers":[{
                "id":"bar", "kind":"box", "shutter":360, "width":1.0, "size":0.1,
                "color":"#FF0000", "accent":"#FF0000", "detail":0.0,
                "keys":[{"property":"x","at":0,"value":0.0},
                        {"property":"x","at":4,"value":1.0}]
            }]}}}
        }))?;
        for (w,h) in [(160,100),(100,160)] {
            let sample = |at| Frame::sample(&t,30,at,w,h);
            let f = sample(2)?;
            for (i,x) in [0.40625,0.46875,0.53125,0.59375].into_iter().enumerate() {
                assert_eq!(f.layers[0][148+4*i],x);
            }
            let blurred = f.pixels(w,h)?;
            let mut still = sample(2)?;
            still.layers[0][18] = 0.;
            let sharp = still.pixels(w,h)?;
            assert_eq!(sharp.get_pixel(w/2+13,h/2)[3],0);
            let edge = blurred.get_pixel(w/2+13,h/2);
            assert_eq!(edge[0],255);
            assert!((1..255).contains(&edge[3]));
            assert_eq!(sample(8)?.layers[0][18],0.);
            assert_eq!(sample(2)?.pixels(w,h)?,blurred);
        }
        Ok(())
    }

    #[test]
    fn blend_modes_preserve_backdrop_and_partial_coverage() -> Result<()> {
        let mut f=Frame{seed:0,seconds:0.,count:2,layers:[[0.;164];16]};
        for i in 0..2 {
            f.layers[i][..16].copy_from_slice(&[
                0.,0.5,0.5,0.5,0.,1.,1.,0.,0.,0.5,0.,0.,0.5,0.,0.,i as f32,
            ]);
        }
        for kind in [0.,7.,8.] {
            f.layers[1][0]=kind;
            for (mode,red) in [128u8,191,64,255,0].into_iter().enumerate() {
                f.layers[1][19]=mode as f32;
                let img=f.pixels(128,96)?;
                assert_eq!(img.get_pixel(64,48).0,[red,0,0,255]);
            }
        }
        // Difference on two half-alpha reds cancels only the overlap.
        f.layers[0][5]=0.5;
        f.layers[1][5]=0.5;
        let img=f.pixels(128,96)?;
        assert_eq!(img.get_pixel(64,48).0,[85,0,0,191]);
        Ok(())
    }

    #[test]
    fn motion_frame_seeks_and_blends(){
        let t:Title=serde_json::from_value(serde_json::json!({"kind":"title","text":"Orbit","id":"foo","x":0.5,"y":0.5,"size":0.1,"start":20,"duration":90,"style":{"motion":{"design":"composition","composition":{"layers":[{"id":"thing","kind":"disc","width":1.0,"opacity":0.5,"size":0.14,"keys":[{"property":"x","at":0,"value":0.5},{"property":"x","at":80,"value":0.85}]}]}}}})).unwrap();
        let sample=|f|Frame::sample(&t,30,f,320,180).unwrap().pixels(320,180).unwrap();
        let a=sample(0);let b=sample(78);
        assert_eq!(a.get_pixel(160,90)[3],128);
        assert_eq!(b.get_pixel(160,90)[3],0);
        assert_eq!(a,sample(0));
        eprintln!("Motion Metal available {}",unsafe{producer_motion_has_gpu()});
    }
}

#[test]
fn curved_vectors_and_feathered_masks_render_in_both_layouts() -> Result<()> {
    let t:Title=serde_json::from_value(serde_json::json!({
        "kind":"title","text":"Path","id":"art","x":0.5,"y":0.5,"size":0.1,"start":0,"duration":10,
        "style":{"motion":{"design":"composition","composition":{"layers":[
            {"id":"badge","kind":"path","color":"#FF0000","accent":"#0000FF","size":0.25,
             "width":0.2,"detail":0,"nodes":[
                {"x":-1,"y":0,"outgoing":[-1,-1]},{"x":1,"y":0,"incoming":[1,-1]},
                {"x":1,"y":1},{"x":-1,"y":1}]}
        ]}}}
    }))?;
    for (w,h) in [(241,161),(161,241)] {
        let (x,y)=(w/2,h/2);
        let mut f=Frame::sample(&t,30,0,w,h)?;
        assert_eq!(f.layers[0][0],23.);
        assert!(f.layers[0][16]>4.);
        let paint=f.pixels(w,h)?;
        assert_eq!(paint.get_pixel(x,y-15).0,[255,0,0,255]);
        assert_eq!(paint.get_pixel(x+40,y+15).0,[0,0,255,255]);
        assert_eq!(paint.get_pixel(x,y-40)[3],0);
        f.layers[0][17]=1.;
        assert_eq!(f.pixels(w,h)?.get_pixel(x,y)[3],0);
        f.layers[1]=f.layers[0];
        f.layers[0][0]=0.;
        f.layers[1][0]=24.;
        f.layers[1][8]=0.2;
        f.count=2;
        let cut=f.pixels(w,h)?;
        assert_eq!(cut.get_pixel(x,y)[3],0);
        assert_eq!(cut.get_pixel(x+60,y)[3],255);
        assert!((1..255).contains(&cut.get_pixel(x+40,y+15)[3]));
        f.layers[1][17]=0.;
        let keep=f.pixels(w,h)?;
        assert_eq!(keep.get_pixel(x,y)[3],255);
        assert_eq!(keep.get_pixel(x+60,y)[3],0);
        f.layers[1][3]=0.;
        assert!(f.pixels(w,h)?.pixels().all(|p|p[3]==0));
    }
    Ok(())
}
