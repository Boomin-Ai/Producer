//! The selected layer is UI state. Only explicit edits reach the authored set.
use super::*;

const KINDS: [&str; 7] = ["Fins","City","Rain","Petals","Slabs","Ribbons","Rings"];
const INPUTS: [&str; 8] = ["Off","Voice","Bass","Music","Beat","Pulse","Guest","Cue"];
const TARGETS: [&str; 10] = ["Motion","X","Y","Z","Scale","Spread","Twist","Speed","Glow","Roughness"];

pub(super) fn selector(layers: &[Value], selected: Option<usize>, width:f32) -> El {
    let cols = ((width/86.) as usize).clamp(2, 8);
    let mut group = col().w_full().gap(3.);
    let mut buttons = row().w_full().gap(3.);
    for slot in 0..=layers.len() {
        if slot > 0 && slot % cols == 0 {
            group = group.child(buttons);
            buttons = row().w_full().gap(3.);
        }
        let index = slot.checked_sub(1);
        let name = index.map_or_else(||"Stage".to_owned(), |i| {
            let kind = layers[i]["kind"].as_u64().unwrap_or(1).clamp(1,7) as usize;
            format!("{slot} · {}", KINDS[kind-1])
        });
        let active = selected == index;
        buttons = buttons.child(button(format!("world-slot-{slot}"),name,active,move |s|{
            s.source_tools.world_layer=index;
            s.source_tools.world_drag=None;
        }).w(0.).min_w(0.).grow(1.).px(3.).checked(active)
        .border(1., color(if active {MINT} else {LINE})));
    }
    group.child(buttons)
}

fn send(s:&mut Studio, index:usize, field:&str, value:f64){
    if s.source_tools.world_layer==Some(index)
        && source_tools::resonance_values(s).is_some_and(|v| v["world"]["layers"].get(index).is_some())
    {
        s.send(RoomCommand::Resonance {key:format!("layer.{index}.{field}"),value});
    }
}

pub(super) fn editor(s:&Studio, layer:&Value, index:usize, width:f32) -> El {
    let wide = width >= 520.;
    let w = if wide { width*0.5-10. } else {width-6.};
    let picker = |field:&'static str, label:&'static str, names:&[&str], base:usize|{
        let value = (layer[field].as_u64().unwrap_or_default() as usize).saturating_sub(base).min(names.len()-1);
        let option = |back:bool|{
            let (id,icon,step) = if back {("Previous","‹",names.len()-1)} else {("Next","›",1)};
            let next = (value+step)%names.len()+base;
            button(format!("world-{field}-{id}"), icon, false, move |s|send(s,index,field,next as f64))
                .label(format!("{id} {label}")).w(24.).px(0.)
        };
        let selector = row().gap(3.).items_center()
                .child(option(true))
                .child(title(names[value],12.,600.,TEXT).w(0.).grow(1.).help(names[value].to_owned()))
                .child(option(false));
        let caption = title(label,11.,500.,MUTED);
        if w < 190. {
            col().w_full().gap(2.).child(caption).child(selector.w_full())
        } else {
            row().w_full().items_center().child(caption.w(62.)).child(selector.w(0.).grow(1.))
        }
    };
    let slider = |field:&'static str,label:&'static str,min:f64,max:f64,default:f64|{
        let value = match field {
            "red"=>&layer["color"][0],
            "green"=>&layer["color"][1],
            "blue"=>&layer["color"][2],
            _=>&layer[field],
        }.as_f64().unwrap_or(default);
        let current=s.source_tools.world_drag.filter(|(i,k,_)|*i==index && *k==field).map_or(value,|(_,_,v)|v);
        let integer=matches!(field,"count"|"seed");
        let display=if integer {format!("{current:.0}")}else{format!("{current:.2}")};
        control(w,label,current,min,max,if integer{1.}else{0.01},default,display, move |s,drag,next|{
            s.source_tools.world_drag=None;
            let next=if integer {next.round()}else{next};
            if let Some(d)=drag{
                if d.cancelled(){return}
                if d.phase!=Phase::Up {
                    s.source_tools.world_drag=Some((index,field,next));
                    return
                }
            }
            send(s,index,field,next);
        })
    };
    let stack=||col().min_w(0.).gap(3.);
    let geometry=live::section(s,stack(),6,"Geometry",||{
        stack().w_full().child(picker("kind","Form",&KINDS,1))
        .child(slider("count","Count",1.,800.,64.))
        .child(slider("seed","Seed",0.,999.,0.))
        .child(slider("x","X",-6.,6.,0.))
        .child(slider("y","Y",-6.,6.,0.))
        .child(slider("z","Z",-6.,3.,0.))
        .child(slider("scale","Scale",0.02,5.,1.))
        .child(slider("spread","Spread",0.,6.,1.))
        .child(slider("twist","Twist",-10.,10.,0.))
        .child(slider("speed","Speed",-5.,5.,1.))
    });
    let response=live::section(s,stack(),7,"Modulation",||{
        stack().w_full().child(picker("signal","Input",&INPUTS,0))
        .child(picker("target","Target",&TARGETS,0))
        .child(slider("amount","Amount",0.,4.,1.))
    });
    let materials=live::section(s,response,3,"Material",||{
        stack().w_full().child(slider("red","Red",0.,1.,1.))
        .child(slider("green","Green",0.,1.,1.))
        .child(slider("blue","Blue",0.,1.,1.))
        .child(slider("roughness","Roughness",0.,1.,0.3))
        .child(slider("glow","Glow",0.,4.,1.))
    });
    if wide{
        row().w_full().gap(12.).child(geometry.w(0.).grow(1.)).child(materials.w(0.).grow(1.))
    } else {
        stack().w_full().child(materials.w_full()).child(geometry.w_full())
    }
}
