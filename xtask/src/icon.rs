//! Renders the app icon procedurally (a tiling-layout glyph on a gradient squircle) and packs
//! it into an .icns with `iconutil`.

use std::fs::File;
use std::io::BufWriter;
use std::path::Path;
use std::process::Command;

/// Signed distance from `(px, py)` to a rounded rectangle (negative inside).
fn rounded_rect_sdf(px: f32, py: f32, x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> f32 {
    let cx = (x0 + x1) / 2.;
    let cy = (y0 + y1) / 2.;
    let hx = (x1 - x0) / 2. - r;
    let hy = (y1 - y0) / 2. - r;
    let dx = (px - cx).abs() - hx;
    let dy = (py - cy).abs() - hy;
    let outside = (dx.max(0.).powi(2) + dy.max(0.).powi(2)).sqrt();
    outside + dx.max(dy).min(0.) - r
}

/// Coverage of a shape at a pixel, from its SDF in pixels (one-pixel antialiasing ramp).
fn coverage(sdf_px: f32) -> f32 {
    (0.5 - sdf_px).clamp(0., 1.)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Straight-alpha "over" compositing of `src` (rgb 0..1) with `alpha` onto `dst` (rgba 0..1).
fn over(dst: &mut [f32; 4], src: [f32; 3], alpha: f32) {
    let out_a = alpha + dst[3] * (1. - alpha);
    if out_a <= 0. {
        return;
    }
    for i in 0..3 {
        dst[i] = (src[i] * alpha + dst[i] * dst[3] * (1. - alpha)) / out_a;
    }
    dst[3] = out_a;
}

/// RGBA8 pixels of a `size`×`size` icon.
pub fn render(size: u32) -> Vec<u8> {
    let s = size as f32;
    let u = s / 1024.; // design grid is 1024 units
                       // macOS icon grid: the squircle body is 824 units, centered.
    let (b0, b1) = (100. * u, 924. * u);
    let body_r = 185. * u;
    // Tiling glyph: one tall window on the left, two stacked on the right.
    let pad = 170. * u;
    let gap = 44. * u;
    let (g0, g1) = (b0 + pad, b1 - pad);
    let mid_x = g0 + (g1 - g0) * 0.56;
    let mid_y = (g0 + g1) / 2.;
    let win_r = 34. * u;
    let windows = [
        (g0, g0, mid_x - gap / 2., g1, 1.0f32),
        (mid_x + gap / 2., g0, g1, mid_y - gap / 2., 0.86),
        (mid_x + gap / 2., mid_y + gap / 2., g1, g1, 0.72),
    ];
    let top = [0.30f32, 0.55, 1.00];
    let bottom = [0.36f32, 0.20, 0.78];

    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let mut c = [0f32; 4];
            // Soft drop shadow under the body.
            let shadow = rounded_rect_sdf(px, py - 12. * u, b0, b0, b1, b1, body_r);
            let shadow_a = (1. - (shadow / (28. * u)).clamp(0., 1.))
                * 0.35
                * if shadow > 0. { 1. } else { 0. };
            over(&mut c, [0., 0., 0.], shadow_a);
            let body = coverage(rounded_rect_sdf(px, py, b0, b0, b1, b1, body_r));
            if body > 0. {
                let t = ((py - b0) / (b1 - b0)).clamp(0., 1.);
                let col = [
                    lerp(top[0], bottom[0], t),
                    lerp(top[1], bottom[1], t),
                    lerp(top[2], bottom[2], t),
                ];
                over(&mut c, col, body);
                for &(x0, y0, x1, y1, a) in &windows {
                    let w = coverage(rounded_rect_sdf(px, py, x0, y0, x1, y1, win_r));
                    if w > 0. {
                        over(&mut c, [1., 1., 1.], w * a * body);
                    }
                }
            }
            for v in &c[..3] {
                out.push((v.clamp(0., 1.) * 255. + 0.5) as u8);
            }
            out.push((c[3].clamp(0., 1.) * 255. + 0.5) as u8);
        }
    }
    out
}

fn write_png(path: &Path, size: u32) -> Result<(), String> {
    let file = File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut enc = png::Encoder::new(BufWriter::new(file), size, size);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut w = enc.write_header().map_err(|e| e.to_string())?;
    w.write_image_data(&render(size)).map_err(|e| e.to_string())
}

/// Write `out` (.icns). Uses a temporary `.iconset` next to it.
pub fn write_icns(out: &Path) -> Result<(), String> {
    let iconset = out.with_extension("iconset");
    let _ = std::fs::remove_dir_all(&iconset);
    std::fs::create_dir_all(&iconset).map_err(|e| e.to_string())?;
    for base in [16u32, 32, 128, 256, 512] {
        write_png(&iconset.join(format!("icon_{base}x{base}.png")), base)?;
        write_png(
            &iconset.join(format!("icon_{base}x{base}@2x.png")),
            base * 2,
        )?;
    }
    let status = Command::new("iconutil")
        .args(["-c", "icns", "-o"])
        .arg(out)
        .arg(&iconset)
        .status()
        .map_err(|e| format!("iconutil: {e}"))?;
    let _ = std::fs::remove_dir_all(&iconset);
    if status.success() {
        Ok(())
    } else {
        Err(format!("iconutil failed ({status})"))
    }
}
