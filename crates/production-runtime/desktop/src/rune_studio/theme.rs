//! Resolve desk paint while constructing a Rune view. Program pixels are separate.
use super::{Color, BG, MINT, MUTED, PANEL, SURFACE, TEXT};
use crate::workspace::DeskTheme;
use rune::{el, El};
use std::cell::Cell;
// Classic colors double as identifiers for the desk paint resolver.
pub(super) const ROW: u32 = 0x111b25;
pub(super) const AVATAR: u32 = 0x152635;
pub(super) const TAB_BORDER: u32 = 0x20303d;
pub(super) const SELECTED_HOVER: u32 = 0x224c40;
pub(super) const TOOL_ICON: u32 = 0xaab4c2;
pub(super) const TOOL_SELECTED: u32 = 0x16352e;
pub(super) const TOOL: u32 = 0x0d151f;
pub(super) const TRANSPORT_BORDER: u32 = 0x213343;
pub(super) const TRANSPORT: u32 = 0x14212d;
pub(super) const TRACK_SELECTED: u32 = 0x18342e;
pub(super) const TRACK: u32 = 0x121f29;
pub(super) const SLIDER_RAIL_COMPACT: u32 = 0x2a3d4c;
pub(super) const SLIDER_RAIL: u32 = 0x354857;
pub(super) const SLIDER_VALUE: u32 = 0x99b6c2;
pub(super) const SEAM: u32 = 0x202b35;
pub(super) const GRIP: u32 = 0x47616d;
pub(super) const GRIP_HOVER: u32 = 0x293b47;

const DOCK_TOP: u32 = 0x131517;
const DOCK_BOTTOM: u32 = 0x0e1012;

thread_local! { static CURRENT: Cell<DeskTheme> = const { Cell::new(DeskTheme::Classic) }; }

pub(super) fn with<T>(theme: DeskTheme, view: impl FnOnce() -> T) -> T {
    let previous = CURRENT.replace(theme);
    let result = view();
    CURRENT.set(previous);
    result
}
pub(super) fn orbital() -> bool { CURRENT.get() == DeskTheme::OrbitalGreen }

pub(super) fn color(token: u32) -> Color {
    let rgb = if orbital() {
        match token {
            BG => 0x060f10,
            PANEL | 0x0b151f | 0x101923 => 0x0b1919,
            SURFACE | 0x111d28 | 0x16232e => 0x192e2c,
            TEXT => 0xecf6f1,
            MUTED => 0x9cb6ac,
            MINT => 0x7be9ad,
            0x193a32 | 0x17372f => 0x155238,
            0x263443 | 0x304151 | 0x273745 | 0x344856 => 0x2c4840,
            0x24343e | 0x21303c => 0x254438,
            ROW => 0x132522,
            AVATAR => 0x223c34,
            TAB_BORDER => 0x29443b,
            SELECTED_HOVER => 0x206747,
            TOOL_ICON => 0xb1c7bc,
            TOOL_SELECTED => 0x194832,
            TOOL => 0x10201c,
            TRANSPORT_BORDER => 0x30493f,
            TRANSPORT => 0x192e28,
            TRACK_SELECTED => 0x194832,
            TRACK => 0x142622,
            SLIDER_RAIL_COMPACT => 0x30483f,
            SLIDER_RAIL => 0x395449,
            SLIDER_VALUE => 0x7be9ad,
            SEAM => 0x21352e,
            GRIP => 0x49695c,
            GRIP_HOVER => 0x2c443a,
            value => value,
        }
    } else {
        match token {
            BG | 0x03070c => 0x08090a,
            PANEL | TOOL | 0x0b151f | 0x101923 | 0x101924 | 0x101a24 => 0x101214,
            ROW | TRACK | 0x0e1c27 | 0x101c27 | 0x101e2b | 0x111c27
                | 0x11212a | 0x12232e | 0x14202a | 0x181e25 => 0x16181b,
            SURFACE | TRANSPORT | AVATAR | 0x111d28 | 0x16232e | 0x182731
                | 0x192b38 => 0x1c1f22,
            SEAM | TAB_BORDER | 0x21303c | 0x223542 | 0x23333e | 0x243240
                | 0x24343e | 0x263443 | 0x263544 | 0x263744 | 0x263747
                | 0x273745 | 0x273746 => 0x2a2e32,
            GRIP_HOVER | 0x294854 | 0x29475c => 0x2e3338,
            TRACK_SELECTED | TOOL_SELECTED | 0x17372f | 0x193a32 | 0x245047 | 0x265349 => 0x363c42,
            TRANSPORT_BORDER | SLIDER_RAIL_COMPACT | 0x304151 | 0x314251
                | 0x344758 | 0x344856 | 0x354657 => 0x40464b,
            SELECTED_HOVER | SLIDER_RAIL => 0x4b5156,
            GRIP | 0x446077 | 0x52636f | 0x557787 | 0x64818f => 0x747474,
            0x708491 => 0x838383,
            0x197c64 | 0x4c9a80 | 0x63b6a3 => 0xb9b9b9,
            MUTED | 0x94aab2 => 0xaaaaaa,
            SLIDER_VALUE | TOOL_ICON => 0xcecece,
            TEXT => 0xf2f2f2,
            value => value,
        }
    };
    let channel = |v: u32| rune::color::srgb_decode((v & 255) as f32 / 255.);
    Color { r: channel(rgb >> 16), g: channel(rgb >> 8), b: channel(rgb), a: 1. }
}

// A room can rebuild at video cadence. Sample the live AppKit preference at most once a second.
fn opaque_controls() -> bool {
    use std::time::{Duration, Instant};
    thread_local! { static SAMPLE: Cell<Option<(Instant, bool)>> = const { Cell::new(None) }; }
    if let Some((sampled, opaque)) = SAMPLE.get() {
        if sampled.elapsed() < Duration::from_secs(1) { return opaque; }
    }
    let opaque = crate::platform::opaque_controls_preferred();
    SAMPLE.set(Some((Instant::now(), opaque)));
    opaque
}

// Docked chrome sits on a solid room backing. Only floating surfaces sample content underneath.
pub(super) fn dock_surface(container: El) -> El {
    if orbital() || opaque_controls() { return container.fill(color(PANEL)); }
    container.gradient(color(DOCK_TOP), color(DOCK_BOTTOM))
}

pub(super) fn sidebar_glass(width: f32) -> El {
    let rail = el().key("shell-material").absolute(0., 0.).w(width).h_full();
    if opaque_controls() {
        return rail.fill(color(PANEL));
    }
    rail.system_material(rune::SystemMaterial::Glass)
        .child(el().w_full().h_full()
            .gradient(color(PANEL).alpha(0.61), color(BG).alpha(0.74)))
}

pub(super) fn frosted(container: El) -> El {
    let opacity = 0.86;
    if opaque_controls() { container.fill(color(PANEL)) }
    else if orbital() { container.backdrop_blur(18.).fill(color(PANEL).alpha(opacity)) }
    else {
        container.backdrop_blur(22.)
            .gradient(color(DOCK_TOP).alpha(opacity), color(DOCK_BOTTOM).alpha(opacity))
    }
}

pub(super) fn overlay_surface(container: El) -> El {
    frosted(container)
        .border(1., color(TRANSPORT_BORDER))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_shell_keeps_secondary_text_legible_on_dark_steel() {
        with(DeskTheme::Classic, || {
            assert_eq!(color(BG).hex(), "#08090aff");
            let contrast = (color(MUTED).luminance() + 0.05) / (color(SURFACE).luminance() + 0.05);
            assert!(contrast >= 4.5);
            for token in [BG, PANEL, ROW, SURFACE, TRANSPORT, TOOL_SELECTED, SEAM, GRIP_HOVER, DOCK_TOP, DOCK_BOTTOM] {
                let ink = color(token);
                assert!(ink.r < ink.g && ink.g < ink.b);
                assert_eq!(ink.a, 1.);
            }
            assert_ne!(color(MINT), color(TOOL_SELECTED));
        });
    }
}
