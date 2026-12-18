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
    pub layers:[[f32;16];16],
}

fn rgb(s:&str)->Result<[f32;3]> {
    let value=u32::from_str_radix(s.strip_prefix('#').context("Missing color")?,16)?;
    Ok([((value>>16)&255) as f32/255.,((value>>8)&255) as f32/255.,(value&255) as f32/255.])
}

impl Frame {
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
        let mut f=Self{seed:c.seed,seconds:((local as i128+scene.offset as i128) as f64/fps as f64).max(0.) as f32,count:c.layers.len() as u32,layers:[[0.;16];16]};
        for (i,l) in c.layers.iter().enumerate(){
            let v=|p|l.sample(p,local);
            let dx=(v("x")-0.5)*w as f64*sx;
            let dy=(v("y")-0.5)*h as f64*sy;
            let x=t.sample("x",local)+pose.x.value(local)+(dx*cos-dy*sin)/w as f64;
            let y=t.sample("y",local)+pose.y.value(local)+(dx*sin+dy*cos)/h as f64;
            let size=v("size")*sx.abs();
            let width=v("width")*(sy.abs()/sx.abs().max(0.00001));
            let index=MOTION_KINDS.iter().position(|p|*p==l.kind).context("Unrecognized drawing primitive")?;
            let [r,g,b]=rgb(&l.color)?;
            let [a,d,e]=rgb(&l.accent)?;
            f.layers[i]=[index as f32,x as f32,y as f32,size as f32,(v("angle")+turn) as f32,
              (v("opacity")*opacity) as f32,width.clamp(0.,1.) as f32,v("speed") as f32,v("detail") as f32,
              r,g,b,a,d,e,i as f32];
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
        let make = |kind: f32| [kind,0.5,0.5,0.28,0.,1.,0.5,1.,0.6,
                                0.72,0.3,0.1,0.2,0.3,0.96,0.];
        for (w,h) in [(160,90),(90,160),(192,108)] {
            for (kinds, extra) in [([1.,2.,4.,4.,11.],7.),([0.,7.,10.,9.,11.],2.),
                                   ([6.,7.,8.,15.,17.],2.)] {
                let mut f=Frame{seed:73,seconds:0.6,count:5,layers:[[0.;16];16]};
                for (i, kind) in kinds.into_iter().enumerate() {
                    f.layers[i]=make(kind);
                    f.layers[i][15]=i as f32;
                }
                if kinds[0]==6. {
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
            let mut f=Frame{seed:0,seconds:0.,count:1,layers:[[0.;16];16]};
            f.layers[0]=[14.,0.5,0.5,0.25,0.,1.,0.5,1.,0.2,1.,0.,0.,0.,0.,1.,0.];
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
    fn machine_primitives_seek_and_cover_both_formats() -> Result<()> {
        for (w,h) in [(320,180),(180,320)] {
            let mut f = Frame { seed:7, seconds:0., count:1, layers:[[0.;16];16] };
            f.layers[0] = [12.,0.5,0.5,0.43,0.,1.,0.22,0.12,0.6,0.6,0.7,0.9,1.,0.3,0.,0.];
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
