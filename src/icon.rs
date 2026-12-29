//! NeoDisk 03. One treemap for the app bundle, window, home and live Dock tile.
use tiny_skia::{Color, FillRule, Paint, Path, PathBuilder, Pixmap, Transform};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Frame {
    Idle,
    Progress(f32),
    Spinner(f32),
    Done(f32),
}

impl Frame {
    pub const IDLE: Frame = Frame::Idle;
}

fn paint(c: [u8; 3], alpha: u8) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(Color::from_rgba8(c[0], c[1], c[2], alpha));
    p.anti_alias = true;
    p
}

fn rounded_rect(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    let k = 0.5523 * r; // cubic approximation of a quarter circle
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}

/// Renders the icon. `inset` shrinks the tile inside the canvas (macOS icons
/// use a 824/1024 body with transparent margins; window icons use the full size).
pub fn render(size: u32, frame: Frame, inset: bool) -> Pixmap {
    let mut pm = Pixmap::new(size, size).expect("icon size");
    let body = if inset { 824.0 / 1024.0 } else { 1.0 };
    let s = size as f32 * body / 100.0;
    let off = size as f32 * (1.0 - body) / 2.0;
    let base = Transform::from_translate(off, off).pre_scale(s, s);
    let cream = [255, 248, 239];
    let orange = [255, 106, 0];
    let mut block = |x, y, w, h, r, color| {
        if let Some(p) = rounded_rect(x, y, w, h, r) {
            pm.fill_path(&p, &paint(color, 255), FillRule::Winding, base, None);
        }
    };
    block(0.0, 0.0, 100.0, 100.0, 23.5, [49, 49, 51]);
    block(0.8, 0.8, 98.4, 98.4, 22.7, [10, 10, 12]);
    let dy = match frame {
        Frame::Done(y) => y,
        _ => 0.0,
    };
    // At Dock thumbnail sizes reserve at least a pixel between adjacent blocks.
    let gap = (1.0 / s).clamp(3.0, 7.0);
    let r = 1.8;
    block(16.0, 18.5 + dy, 43.5 - gap, 42.5, r, cream);
    block(59.5, 18.5 + dy, 24.5, 23.5 - gap, r, cream);
    block(59.5, 42.0 + dy, 24.5, 19.0, r, orange);
    block(16.0, 61.0 + gap + dy, 50.0 - gap, 21.5 - gap, r, cream);
    block(66.0, 61.0 + gap + dy, 18.0, 21.5 - gap, r, cream);
    // A separate progress track leaves the orange hotspot identifiable.
    if let Frame::Progress(_) | Frame::Spinner(_) = frame {
        block(21.0, 87.0, 58.0, 5.0, 2.5, [77, 72, 68]);
        let (x, width) = match frame {
            Frame::Progress(f) => (21.0, 58.0 * f.clamp(0.0, 1.0)),
            Frame::Spinner(t) => (
                21.0 + 21.0 * (1.0 - (t * std::f32::consts::TAU).cos()),
                16.0,
            ),
            _ => unreachable!(),
        };
        if width > 0.0 {
            block(x, 87.0, width, 5.0, 2.5_f32.min(width / 2.0), orange);
        }
    }
    pm
}

/// Straight (non-premultiplied) RGBA bytes, as window-icon APIs expect.
pub fn rgba(pm: &Pixmap) -> Vec<u8> {
    pm.pixels()
        .iter()
        .flat_map(|p| {
            let c = p.demultiply();
            [c.red(), c.green(), c.blue(), c.alpha()]
        })
        .collect()
}

pub fn png(size: u32, frame: Frame, inset: bool) -> Vec<u8> {
    render(size, frame, inset).encode_png().unwrap_or_default()
}

/// Animation frame for a scan in progress (`fraction` is `None` when unknown).
pub fn scanning_frame(fraction: Option<f32>, time: f32) -> Frame {
    fraction
        .map(Frame::Progress)
        .unwrap_or(Frame::Spinner(time * 0.6))
}

pub fn done_frame(t: f32) -> Frame {
    Frame::Done(-(t * 9.0).sin().abs() * 3.0 * (1.0 - t / 1.2).max(0.0))
}

/// Writes every icon asset into `dir`: PNGs, a Windows `.ico` and, on macOS,
/// an `.icns` built with `iconutil`.
pub fn write_assets(dir: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    for s in [16u32, 32, 48, 64, 128, 256, 512, 1024] {
        std::fs::write(
            dir.join(format!("icon-{s}.png")),
            png(s, Frame::IDLE, false),
        )?;
    }
    // .ico with embedded PNG images (supported since Windows Vista)
    let sizes = [16u32, 24, 32, 48, 64, 128, 256];
    let images: Vec<Vec<u8>> = sizes.iter().map(|s| png(*s, Frame::IDLE, false)).collect();
    let mut ico = Vec::new();
    ico.extend_from_slice(&[0, 0, 1, 0]);
    ico.extend_from_slice(&(sizes.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * sizes.len() as u32;
    for (s, img) in sizes.iter().zip(&images) {
        let b = if *s >= 256 { 0 } else { *s as u8 };
        ico.extend_from_slice(&[b, b, 0, 0]);
        ico.extend_from_slice(&1u16.to_le_bytes());
        ico.extend_from_slice(&32u16.to_le_bytes());
        ico.extend_from_slice(&(img.len() as u32).to_le_bytes());
        ico.extend_from_slice(&offset.to_le_bytes());
        offset += img.len() as u32;
    }
    for img in &images {
        ico.extend_from_slice(img);
    }
    std::fs::write(dir.join("NeoDisk.ico"), ico)?;
    // macOS iconset → icns
    let set = dir.join("NeoDisk.iconset");
    std::fs::create_dir_all(&set)?;
    for s in [16u32, 32, 128, 256, 512] {
        std::fs::write(
            set.join(format!("icon_{s}x{s}.png")),
            png(s, Frame::IDLE, true),
        )?;
        std::fs::write(
            set.join(format!("icon_{s}x{s}@2x.png")),
            png(s * 2, Frame::IDLE, true),
        )?;
    }
    if cfg!(target_os = "macos") {
        let ok = std::process::Command::new("iconutil")
            .arg("-c")
            .arg("icns")
            .arg(&set)
            .arg("-o")
            .arg(dir.join("NeoDisk.icns"))
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok {
            let _ = std::fs::remove_dir_all(&set);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_all_states() {
        for f in [
            Frame::IDLE,
            scanning_frame(Some(0.4), 1.0),
            scanning_frame(None, 2.0),
            done_frame(0.3),
        ] {
            let pm = render(64, f, true);
            assert_eq!(pm.width(), 64);
            // the centre is opaque, the inset corner is transparent
            assert_eq!(pm.pixel(32, 40).unwrap().alpha(), 255);
            assert_eq!(pm.pixel(0, 0).unwrap().alpha(), 0);
        }
    }
}
