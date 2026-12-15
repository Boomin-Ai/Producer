//! Rasterize the actual Rune display list in tests, including glyph and image
//! atlases. This works on build workers without an attached Metal device.
use super::Studio;
use rune::render::cpu_boot as cpu;

pub(super) fn capture(
    rt: &mut rune::Runtime<Studio>,
    width: u32,
    height: u32,
    path: &std::path::Path,
) {
    cpu::fill_masks(&mut rt.text.atlas, 2);
    let scene = cpu::Scene::new(
        &rt.instances,
        &rt.text.atlas,
        &rt.images,
        (width, height),
        rt.clear_color(),
    )
    .srgb_blend(rt.srgb_blend())
    .fade_stops(rt.fade_stops())
    .font_smoothing(rt.font_smoothing());
    let scene = if let Some(feature) = scene.needs_gpu() {
        // Keep tests usable with native video surfaces or compositor-only
        // effects. Never mistake such a capture for a check of live video.
        eprintln!(
            "{} · CPU preview omits GPU-only feature {feature:?}",
            path.display()
        );
        scene.degraded(true)
    } else {
        scene
    };
    let mut pixels = vec![0u8; width as usize * height as usize * 4];
    cpu::paint(&scene, &mut cpu::Target::new(&mut pixels, width, height), 2)
        .unwrap_or_else(|feature| panic!("Cannot rasterize {} · {feature:?}", path.display()));
    // Rune's CPU target is packed BGRA, while write_png expects RGBA.
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    rune::render::write_png(path, width, height, &pixels).unwrap();
}

/// Load only when explicitly requested by a private visual test. No live
/// graph, media adapters, output, or saved document is opened for writes.
pub(super) fn prepare_media(s: &mut Studio) -> anyhow::Result<()> {
    if std::env::var("PRODUCER_CAPTURE_MEDIA").as_deref() != Ok("1") {
        return Ok(());
    }
    let path = std::env::var_os("PRODUCER_MONITOR_FIXTURE")
        .ok_or_else(|| anyhow::anyhow!("Choose PRODUCER_MONITOR_FIXTURE"))?;
    s.nle.load_monitor_fixture(std::path::Path::new(&path))?;
    super::timeline::setup(std::sync::Arc::new(|| {}));
    Ok(())
}
