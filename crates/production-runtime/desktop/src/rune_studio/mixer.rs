use super::*;
use crate::model::Lane;
use super::panel_frame as frame;

const RAIL: u32 = 0x263744;
const ZONES: [(f32, f32, u32); 3] = [
    (0., 0.7, 0x34d6a5),
    (0.7, 0.9, 0xedc25b),
    (0.9, 1., 0xff6269),
];
const GAIN_STEP: f32 = 0.02;

pub(super) fn channels(s: &Studio, edge: Edge, compact: bool) -> El {
    let snapshot = &s.live.as_ref().unwrap().snapshot;
    let stack = edge.side();
    let mut channels = (if stack { col() } else { row() }).key("mixer-channels").w_full().min_w(0.).gap(8.);
    let mut count = 0;
    for lane in &snapshot.project.lanes {
        if lane.kind == "audio" || matches!(lane.source.as_str(), "movie" | "take") {
            channels = channels.child(channel(snapshot, lane, compact, stack));
            count += 1;
        }
    }
    if count == 0 {
        return channels.child(title("No audio sources", 11., 500., MUTED));
    }
    if stack { return channels; }
    if !compact && count == 1 {
        channels = channels.justify_center();
    }
    channels.scroll_x()
}

fn channel(snapshot: &Snapshot, lane: &Lane, compact: bool, stack: bool) -> El {
    let peak = snapshot.mixer_peaks.get(&lane.source).copied().unwrap_or(0.);
    let level = meter_level(peak * lane.gain, lane.muted);
    let db = gain_readout(lane.gain);
    let mute = panels::send_tool(
        &format!("mute-{}", lane.source),
        if lane.muted { "mic-off" } else { "mic" },
        &format!("{} {}", if lane.muted { "Unmute" } else { "Mute" }, lane.label),
        lane.muted,
        RoomCommand::Gain {
            source: lane.source.clone(),
            gain: lane.gain,
            muted: !lane.muted,
        },
    ).size(26., 26.);
    let name = title(&lane.label, 11., 550., TEXT).help(&lane.label);
    let readout = title(&db, 10., 450., MUTED);
    let fader = fader(lane, level, &db, compact || stack, "");
    if stack {
        return col().key(format!("mixer-channel-{}", lane.source)).w_full().min_w(0.).gap(2.)
            .child(row().w_full().items_center().gap(4.)
                .child(name.min_w(0.).grow(1.).shrink()).child(readout))
            .child(row().items_center().gap(6.).child(mute).child(fader));
    }
    if compact {
        row().items_center().gap(6.)
            .child(mute)
            .child(name.max_w(110.))
            .child(fader)
            .child(readout.w(46.))
    } else {
        col().w(102.).items_center().gap(4.)
            .child(name.max_w(98.))
            .child(readout)
            .child(fader)
            .child(mute)
    }
}

pub(super) fn shortcut_mic_controls(snapshot: &Snapshot) -> Option<El> {
    let lane = snapshot.project.lanes.iter().find(|lane| lane.source == "microphone")?;
    let peak = snapshot.mixer_peaks.get(&lane.source).copied().unwrap_or(0.);
    let level = meter_level(peak * lane.gain, lane.muted);
    let db = gain_readout(lane.gain);
    let mute = command("quick-mic-mute", if lane.muted { "Unmute program mic" } else { "Mute program mic" },
        lane.muted, RoomCommand::Gain { source: lane.source.clone(), gain: lane.gain, muted: !lane.muted });
    let gain = row().items_center().gap(4.).flex_wrap()
        .child(title("Program mic gain", 11., 500., MUTED))
        .child(fader(lane, level, &db, true, "quick-"))
        .child(title(db, 11., 500., MUTED));
    Some(col().gap(4.).child(gain).child(mute.self_start()))
}

fn gain_readout(gain: f32) -> String {
    if gain == 0. { "−∞ dB".into() } else { format!("{:+.1} dB", 20. * gain.log10()) }
}

pub(super) fn meter_level(amplitude: f32, muted: bool) -> f32 {
    if muted || !amplitude.is_finite() || amplitude <= 0. {
        return 0.;
    }
    ((20. * amplitude.log10() + 60.) / 60.).clamp(0., 1.)
}

fn fader(lane: &Lane, level: f32, db: &str, compact: bool, prefix: &str) -> El {
    sized_fader(lane,level,db,compact,prefix,if compact {84.} else {80.})
}

fn sized_fader(lane: &Lane, level: f32, db: &str, compact: bool, prefix: &str, span: f32) -> El {
    let knob = lane.gain / 2. * span;
    let mut rail = el().size(if compact { span } else { 8. }, if compact { 8. } else { span })
        .clip_rounded(4.).radius(4.).fill(color(RAIL));
    for (start, end, tint) in ZONES {
        let length = (level.min(end) - start).max(0.) * span;
        if length > 0. {
            let segment = if compact {
                el().absolute(start * span, 0.).size(length, 8.)
            } else {
                el().absolute(0., span * (1. - start) - length).size(8., length)
            };
            rail = rail.child(segment.fill(color(tint)));
        }
    }
    let handle = if compact {
        el().absolute(knob, 5.).size(12., 16.)
    } else {
        el().absolute(3., span - knob).size(20., 12.)
    };
    let source = lane.source.clone();
    let step_source = source.clone();
    let limit_source = source.clone();
    let accessible_source = source.clone();
    el().key(format!("{prefix}gain-{source}"))
        .size(if compact { span + 12. } else { 26. }, if compact { 26. } else { span + 12. })
        .role("slider")
        .label(format!("{} gain", lane.label))
        .help(format!("{} · {}{}", lane.label, db, if lane.muted { " · Muted" } else { "" }))
        .range_value(lane.gain.into(), 0., 2.)
        .range_step(GAIN_STEP.into())
        .cursor(if compact { rune::Cursor::ResizeEw } else { rune::Cursor::ResizeNs })
        .child(if compact { rail.absolute(6., 9.) } else { rail.absolute(9., 6.) })
        .child(handle.radius(3.).fill(color(if lane.muted { MUTED } else { TEXT })))
        .on_drag(move |s: &mut Studio, drag, _| {
            if drag.cancelled() {
                return;
            }
            let position = if compact { drag.x - 6. } else { span + 6. - drag.y };
            let gain = (position / span * 2.).clamp(0., 2.);
            // Quantize pointer updates so the durable gain queue stays responsive while scrubbing.
            let gain = if drag.phase == rune::Phase::Up { gain } else { (gain / GAIN_STEP).round() * GAIN_STEP };
            if drag.phase == rune::Phase::Down || drag.phase == rune::Phase::Up
                || s.mixer_scrub.is_none_or(|(last, at)| last != gain && at.elapsed() >= Duration::from_millis(40))
            {
                s.mixer_scrub = Some((gain, Instant::now()));
                set_gain(s, &source, |_| gain);
            }
        })
        .on_step(move |s, delta, _| set_gain(s, &step_source, |gain| gain + delta as f32 * GAIN_STEP))
        .on_step_limit(move |s, max, _| set_gain(s, &limit_source, |_| if max { 2. } else { 0. }))
        .on_set_value(move |s, gain, _| set_gain(s, &accessible_source, |_| gain as f32))
}

fn set_gain(s: &mut Studio, source: &str, next: impl FnOnce(f32) -> f32) {
    let Some(lane) = s.live.as_ref().and_then(|l| l.snapshot.project.lanes.iter().find(|l| l.source == source)) else {
        return;
    };
    s.send(RoomCommand::Gain {
        source: source.to_owned(),
        gain: next(lane.gain).clamp(0., 2.),
        muted: lane.muted,
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn meter_preserves_the_production_scale_and_mute() {
        use super::meter_level;
        assert_eq!(meter_level(0., false), 0.);
        assert_eq!(meter_level(0.001, false), 0.);
        assert!((meter_level(0.1, false) - 2. / 3.).abs() < 0.0001);
        assert_eq!(meter_level(2., false), 1.);
        assert_eq!(meter_level(1., true), 0.);
    }
}

fn listen(source: &str, selected: bool) -> El {
    let id: Arc<str> = source.into();
    let help = if selected {"Stop listening"} else if source == "@program" {
        "Listen to Program locally · Use headphones"
    } else { "Listen before the fader and mute · Use headphones" };
    panels::tool(&format!("listen-{source}"), "headphones", help, selected, move |s| {
        if let Some(l) = &s.live {
            let mut cue = l.handle.listen.lock().unwrap();
            *cue = (cue.as_deref() != Some(id.as_ref())).then(||id.clone());
        }
    }).size(26.,26.).radius(frame::CONTROL)
        .fill(color(if selected {0x265547} else {SURFACE}))
}

fn meter(peak:f32, span:f32, vertical:bool)->El {
    let level=meter_level(peak,false);
    let mut rail=el().radius(2.).clip_rounded(2.).fill(color(0x202529))
        .size(if vertical {10.} else {span},if vertical {span} else {5.});
    for (lo,hi,tint) in ZONES {
        let length=(level.min(hi)-lo).max(0.)*span;
        if length<=0. {continue;}
        let band=if vertical {
            el().absolute(0.,span*(1.-lo)-length).size(10.,length)
        } else {el().absolute(lo*span,0.).size(length,5.)};
        rail=rail.child(band.fill(color(tint)));
    }
    rail
}

fn peak_text(sample:f32)->El {
    let label=if sample<0.001 {"−∞".to_owned()} else {format!("{:.1}",20.*sample.log10())};
    title(label,11.,600.,if sample>=1. {0xff747b} else if sample>0.001 {MINT} else {MUTED})
        .help("Peak level in dBFS")
}

fn fx_buttons(snap:&Snapshot, lane:&Lane)->El {
    let current=snap.project.channel_fx.get(&lane.source).copied().unwrap_or_default();
    let mut fx=row().gap(4.).items_center();
    for (key,name,on,help) in [
        ("low","80 Hz",current.low_cut,"High-pass filter · Reduce rumble below 80 Hz"),
        ("comp","Comp",current.compress,"Stereo compressor · −12 dBFS, 3:1, 5 ms attack, 120 ms release"),
    ] {
        let mut next=current;
        if key=="low" { next.low_cut=!on; } else { next.compress=!on; }
        let id=lane.source.clone();
        fx=fx.child(button(format!("fx-{key}-{id}"),name,on,move |s| {
            s.send(RoomCommand::ChannelFx{source:id.clone(),fx:next});
        }).checked(on).px(5.).h(23.).help(help)
          .fill(color(if on {0x235444} else {SURFACE})));
    }
    fx
}

fn strip_tools(lane:&Lane, selected:bool)->El {
    let mute=panels::send_tool(&format!("mute-{}",lane.source),
        if lane.muted {"volume-off"} else {"volume"},
        &format!("{} {}",if lane.muted {"Unmute"} else {"Mute"},lane.label), lane.muted,
        RoomCommand::Gain{source:lane.source.clone(),gain:lane.gain,muted:!lane.muted})
        .size(26.,26.).checked(lane.muted).radius(frame::CONTROL)
        .fill(color(if lane.muted {0x78373d} else {SURFACE}));
    row().gap(5.).items_center().child(mute).child(listen(&lane.source, selected))
}

fn level_strip(peaks:&[f32], span:f32)->El {
    let mut marks=el().size(24.,span);
    for n in [0,6,12,18,24,36,48,60] {
        if span < 171. && n%12!=0 {continue;}
        let y=(n as f32/60.*span-6.).clamp(0.,span-12.);
        marks=marks.child(title(if n==0 {"0".into()} else {format!("−{n}")},9.,500.,MUTED)
            .absolute(0.,y).h(12.));
    }
    let mut strip=row().gap(4.).items_center();
    for &p in peaks {strip=strip.child(meter(p,span,true));}
    strip.child(marks)
}

fn unity(lane:&Lane)->El {
    let source=lane.source.clone();
    button(format!("unity-{source}"),gain_readout(lane.gain),false,
        move |s| set_gain(s,&source,|_|1.)).h(23.).px(5.).help("Reset gain to 0 dB")
}

pub(super) fn panel(s:&Studio,w:f32,h:f32)->El {
    let live=s.live.as_ref().unwrap();
    let snap=&live.snapshot;
    let cue=live.handle.listen.lock().unwrap().clone();
    let lanes=snap.project.lanes.iter().filter(|l|l.kind=="audio" || matches!(l.source.as_str(),"movie"|"take"))
        .collect::<Vec<_>>();
    if s.panel_view(PanelId::Mixer) == crate::workspace::PanelView::Meters {
        // Read the same post-fader peaks as the mixer. This view cannot alter the mix.
        let mut bank = col().key("mixer-meter-bank").gap(frame::GAP).padding(frame::INSET)
            .min_h(0.).min_w(0.).w_full().h_full();
        let span = (w - 2.*frame::INSET - 52.).max(32.);
        let channel = |label:&str, peak:f32| row().items_center().gap(5.)
            .child(title(label,10.,600.,MUTED).w(10.)).child(meter(peak,span-10.,false))
            .child(peak_text(peak));
        let mut levels = col().gap(4.).min_w(0.).w_full()
            .child(title("Program · dBFS",11.,650.,MINT))
            .child(channel("L",snap.program_peak[0])).child(channel("R",snap.program_peak[1]));
        for lane in lanes {
            let peak = if lane.muted {0.} else {
                snap.mixer_peaks.get(&lane.source).copied().unwrap_or(0.) * lane.gain
            };
            levels = levels.child(row().items_center().gap(5.).h(20.)
                .child(title(&lane.label,11.,550.,TEXT).min_w(0.).grow(1.).help(&lane.label))
                .child(if lane.muted {title("Muted",10.,550.,MUTED)} else {peak_text(peak)}))
                .child(meter(peak,(w-2.*frame::INSET).max(32.),false));
        }
        bank=bank.child(levels);
        return bank.scroll(Default::default());
    }
    // A resized center can still fit a complete bank above a tall scene dock.
    // Reserve space for the meter, processing, gain and listening controls.
    let rows=s.compact_view(PanelId::Mixer);
    let vertical=!rows && w>=405. && h>=275.;
    let shelf=!rows && w>=405. && !vertical;
    if h<100. {return channels(s,Edge::Bottom,true);}
    let inner=(w-frame::INSET*2.).max(115.);
    let span=(h-192.).clamp(80.,540.);
    let count=lanes.len()+1;
    let width=if vertical {((inner-(count-1) as f32*frame::GAP)/count as f32).floor().clamp(118.,245.)}
        else if shelf {((inner-(count-1) as f32*frame::GAP)/count as f32).floor().clamp(192.,282.)}
        else {inner};
    let program=snap.program_peak;
    let mut heading=row().items_center().gap(frame::GAP).h(frame::BAR);
    if w >= 260. && s.header_label(PanelId::Mixer) {heading=heading.child(title("Audio mixer",13.,650.,TEXT));}
    if let Some(source)=cue.as_deref() {
        let label=lanes.iter().find(|l| l.source==source).map_or("Program",|l|l.label.as_str());
        heading=heading.child(button("stop-cue",format!("Stop listening · {label}"),true,|s| {
            if let Some(l)=&s.live {*l.handle.listen.lock().unwrap()=None;}
        }).h(24.).min_w(0.).shrink());
        if live.handle.studio_audio.monitor_failed() {
            heading=heading.child(title("Output unavailable",11.,500.,0xff747b));
        }
    } else {
        heading=heading.child(title("48 kHz",11.,550.,MUTED));
        if w>=365. {heading=heading.child(title("Stereo",11.,500.,MUTED));}
    }
    if w>=270. || cue.is_none() { heading=heading.child(el().grow(1.)).child(title("Peak · dBFS",10.,550.,MUTED)); }
    let mut bank=(if shelf || vertical {row()} else {col()}).gap(frame::GAP).min_h(0.).min_w(0.);
    let cell=|on:bool| col().w(width).min_w(width).gap(if rows {2.} else {frame::GAP}).padding(if rows {4.} else {8.})
        .radius(frame::RADIUS).border(1.,color(if on {0x4c9a80}else{theme::SEAM}))
        .fill(color(if on {0x142823} else {theme::TRACK}));
    let master=cue.as_deref()==Some("@program");
    let mut out=cell(master).key("program-levels")
        .child(row().w_full().items_center().gap(5.).child(title("Program",12.,650.,MINT).grow(1.))
            .child(listen("@program",master)));
    if vertical {
        out=out.items_center()
            .child(row().gap(7.).child(title("L",10.,550.,MUTED)).child(peak_text(program[0]))
                .child(title("R",10.,550.,MUTED)).child(peak_text(program[1])))
            .child(level_strip(&program,span+60.))
            .child(title("Stereo output",11.,500.,MUTED));
    } else {
        for (idx,p) in program.into_iter().enumerate() {
            out=out.child(row().items_center().gap(5.).child(title(if idx==0 {"L"} else {"R"},10.,550.,MUTED).w(10.))
                .child(meter(p,(width-75.).max(30.),false)).child(peak_text(p)));
        }
    }
    let mut output=Some(out); if !vertical {bank=bank.child(output.take().unwrap());}
    for (i,lane) in lanes.iter().enumerate() {
        let selected=cue.as_deref()==Some(lane.source.as_str());
        let peak=snap.mixer_peaks.get(&lane.source).copied().unwrap_or(0.);
        let post=if lane.muted {0.} else {peak*lane.gain};
        let mut ch=cell(selected).key(format!("mixer-channel-{}",lane.source))
            .child(row().w_full().items_center().gap(5.).child(title(format!("{:02}",i+1),10.,600.,MUTED))
                .child(title(&lane.label,12.,600.,TEXT).grow(1.).help(&lane.label))
                .child(if lane.muted {title("Muted",10.,600.,0xff858b)} else {peak_text(post)}));
        let db=gain_readout(lane.gain);
        if vertical {
            ch=ch.items_center().child(fx_buttons(snap,lane))
                .child(row().items_center().gap(15.).child(sized_fader(lane,0.,&db,false,"",span))
                    .child(level_strip(&[post],span)))
                .child(unity(lane)).child(strip_tools(lane,selected));
        } else {
            let short=width<185.;
            let len=(width-if short {31.} else {102.}).max(48.);
            let mut line=row().items_center().gap(6.);
            if !short {line=line.child(strip_tools(lane,selected));}
            ch=ch.child(line.child(sized_fader(lane,meter_level(peak*lane.gain,lane.muted),&db,true,"",len)));
            if short { ch=ch.child(row().gap(4.).items_center().child(strip_tools(lane,selected)).child(unity(lane))); }
            if h>=157. || !shelf {
                let mut tools=row().items_center().gap(5.).child(fx_buttons(snap,lane));
                if !short {tools=tools.child(el().grow(1.)).child(unity(lane));}
                ch=ch.child(tools);
            }
        }
        bank=bank.child(ch);
    }
    if let Some(out)=output {bank=bank.child(out);}
    // Keep horizontal scroll offsets from carrying into the vertical bank.
    let bank=bank.key(if vertical {"strips"} else if shelf {"shelf"} else {"rail"});
    let content=if vertical || shelf {bank.h(0.).grow(1.).items_start().scroll_x()}
        else {bank.h(0.).grow(1.).scroll(Default::default())};
    col().key("studio-mixer").w_full().h_full().min_h(0.).min_w(0.).px(frame::INSET)
        .child(heading).child(content)
}
