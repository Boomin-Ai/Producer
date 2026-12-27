fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rerun-if-changed=native/macos.m");
        println!("cargo:rerun-if-changed=native/gpu_scheduler.h");
        println!("cargo:rerun-if-changed=native/gpu_scheduler.m");
        println!("cargo:rerun-if-changed=native/slog3.inc");
        println!("cargo:rerun-if-changed=native/live_grade.inc");
        println!("cargo:rerun-if-changed=native/motion_schedule.h");
        println!("cargo:rerun-if-changed=native/motion_compositor.metal");
        println!("cargo:rerun-if-changed=native/motion_compositor.m");
        println!("cargo:rerun-if-changed=native/motion_compute.inc");
        println!("cargo:rerun-if-changed=native/light_wheel.metal");
        // Only trusted engine code is compiled. Documents supply typed parameters.
        let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
        let mut shader = std::fs::read("native/light_wheel.metal").unwrap();
        for source in ["evolution_machine", "evolution_horizon", "evolution_stage"] {
            let file = format!("native/{source}.metal");
            println!("cargo:rerun-if-changed={file}");
            shader.push(b'\n');
            shader.extend(std::fs::read(file).unwrap());
        }
        shader.push(0);
        let data = format!("static const char producerWheelMSL[] = {{ {} }};\n",
            shader.iter().map(u8::to_string).collect::<Vec<_>>().join(","));
        std::fs::write(out.join("producer_effect_code.h"), data).unwrap();
        println!("cargo:rerun-if-changed=native/motion_world.inc");
        println!("cargo:rerun-if-changed=native/motion_world.m");
        println!("cargo:rerun-if-changed=native/motion_reader.m");
        println!("cargo:rerun-if-changed=native/motion_source.inc");
        println!("cargo:rerun-if-changed=native/source_index.inc");
        println!("cargo:rerun-if-changed=native/interactive_mix.metal");
        println!("cargo:rerun-if-changed=native/interactive_mix.inc");
        println!("cargo:rerun-if-changed=native/fast_overlay.inc");
        println!("cargo:rerun-if-changed=native/geometry.metal");
        cc::Build::new().include(&out).define("PRODUCER_COMPUTE_EFFECTS", None).file("native/gpu_scheduler.m").file("native/motion_compositor.m").file("native/motion_world.m").file("native/motion_reader.m")
            .flag("-fobjc-arc").flag("-fblocks").flag("-mmacosx-version-min=13.0")
            .opt_level(3).compile("producer_motion_compositor");
        println!("cargo:rerun-if-changed=native/monkey.m");
        println!("cargo:rerun-if-changed=native/studio_browser.m");
        println!("cargo:rerun-if-changed=native/studio_browser.h");
        println!("cargo:rerun-if-changed=native/assistant_voice.m");
        println!("cargo:rerun-if-changed=native/studio_audio.c");
        println!("cargo:rerun-if-changed=native/room.h");
        println!("cargo:rerun-if-changed=native/recording.inc");
        println!("cargo:rerun-if-changed=native/p0_pressure.inc");
        println!("cargo:rerun-if-changed=native/render_graph.inc");
        println!("cargo:rerun-if-changed=native/rehearsal_timing.inc");
        println!("cargo:rerun-if-changed=native/geometry.inc");
        println!("cargo:rerun-if-changed=native/mesh_stream.inc");
        println!("cargo:rerun-if-changed=native/rigid_body.inc");
        println!("cargo:rerun-if-changed=native/stream_archive.inc");
        println!("cargo:rerun-if-changed=native/actor_shadows.inc");
        println!("cargo:rerun-if-changed=native/mirror.inc");
        println!("cargo:rerun-if-changed=native/graph_quality.inc");
        println!("cargo:rerun-if-changed=native/mesh_visibility.inc");
        println!("cargo:rerun-if-changed=native/scene_graph.inc");
        if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("aarch64") {
            let extension = "../../../shared/macos/virtual_camera_extension.m";
            println!("cargo:rerun-if-changed={extension}");
            println!("cargo:rerun-if-changed=../../../shared/macos/main_thread.h");
            println!("cargo:rerun-if-changed=native/virtual_camera.m");
            cc::Build::new().file(extension).file("native/virtual_camera.m")
                .flag("-fobjc-arc").flag("-fblocks").flag("-Wno-deprecated-declarations")
                .compile("producer_virtual_camera");
            for framework in ["SystemExtensions", "CoreMediaIO"] {
                println!("cargo:rustc-link-lib=framework={framework}");
            }
        }
        cc::Build::new().file("native/studio_audio.c").flag("-mmacosx-version-min=13.0").compile("producer_studio_audio");
        println!("cargo:rerun-if-env-changed=PRODUCER_CEF_ROOT");
        println!("cargo:rerun-if-changed=native/chromium_tab.m");
        println!("cargo:rerun-if-changed=native/chromium_tab.h");
        println!("cargo:rerun-if-changed=native/chromium_discord.inc");
        println!("cargo:rerun-if-env-changed=PRODUCER_CHROMIUM_DEV");
        println!("cargo:rerun-if-changed=native/chromium_media_consent.inc");
        println!("cargo:rerun-if-changed=native/chromium_camera.h");
        println!("cargo:rerun-if-changed=native/chromium_camera.m");
        println!("cargo:rerun-if-changed=native/brand_review_player.m");
        println!("cargo:rerun-if-changed=native/clip_preview.m");
        println!("cargo:rerun-if-changed=native/brand_review_audio.inc");
        println!("cargo:rerun-if-changed=native/brand_review_stats.inc");
        println!("cargo:rerun-if-changed=native/brand_review_render.inc");
        println!("cargo:rerun-if-changed=native/brand_review_metrics.h");
        let mut platform = cc::Build::new();
        if let Some(sdk) = std::env::var_os("PRODUCER_CEF_ROOT") {
            platform.include(sdk).define("PRODUCER_CEF", None).define("NR_CEF_DISCORD_BRIDGE", None);
            println!("cargo:rustc-env=PRODUCER_BUNDLED_CHROMIUM=1");
        }
        println!("cargo:rerun-if-env-changed=PRODUCER_CEF_SITE_PERMISSION_FIXTURE");
        if std::env::var_os("PRODUCER_CEF_SITE_PERMISSION_FIXTURE").is_some() {
            platform.define("NR_CEF_SITE_PERMISSION_FIXTURE", None);
        }
        platform.file("native/chromium_tab.m").file("native/chromium_camera.m")
            .file("native/macos.m")
            .file("native/monkey.m")
            .file("native/brand_review_player.m")
            .file("native/clip_preview.m")
            .file("native/studio_browser.m")
            .file("native/assistant_voice.m")
            .flag("-fobjc-arc")
            .flag("-fblocks")
            .flag("-Wno-deprecated-declarations")
            .flag("-mmacosx-version-min=13.0")
            .compile("producer_room_platform");
        for framework in [
            "Foundation",
            "UniformTypeIdentifiers",
            "AppKit",
            "Security",
            "ImageIO",
            "AVFoundation",
            "AVKit",
            "AudioToolbox",
            "MediaToolbox",
            "ScreenCaptureKit",
            "CoreMedia",
            "CoreVideo",
            "VideoToolbox",
            "CoreText",
            "Metal",
            "QuartzCore",
            "CoreGraphics",
            "CoreImage",
            "IOSurface",
        ] {
            println!("cargo:rustc-link-lib=framework={framework}");
        }
    }
}
