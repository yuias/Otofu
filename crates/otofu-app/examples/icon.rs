//! Regenerates `icon/Otofu.icns` and `icon/otofu.ico` from `icon/otofu.svg`.
//! The results are committed so that no build needs `iconutil`; run this after
//! editing the SVG.

use std::{fs, path::Path, process::Command};

use resvg::{tiny_skia, usvg};

fn main() {
    let icon_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("icon");
    let svg = fs::read(icon_dir.join("otofu.svg")).unwrap();
    let tree = usvg::Tree::from_data(&svg, &usvg::Options::default()).unwrap();
    let png = |size: u32| -> Vec<u8> {
        let mut pixmap = tiny_skia::Pixmap::new(size, size).unwrap();
        let scale = size as f32 / tree.size().width();
        resvg::render(
            &tree,
            tiny_skia::Transform::from_scale(scale, scale),
            &mut pixmap.as_mut(),
        );
        pixmap.encode_png().unwrap()
    };

    let iconset = std::env::temp_dir().join("Otofu.iconset");
    let _ = fs::remove_dir_all(&iconset);
    fs::create_dir_all(&iconset).unwrap();
    for (name, size) in [
        ("icon_16x16", 16),
        ("icon_16x16@2x", 32),
        ("icon_32x32", 32),
        ("icon_32x32@2x", 64),
        ("icon_128x128", 128),
        ("icon_128x128@2x", 256),
        ("icon_256x256", 256),
        ("icon_256x256@2x", 512),
        ("icon_512x512", 512),
        ("icon_512x512@2x", 1024),
    ] {
        fs::write(iconset.join(format!("{name}.png")), png(size)).unwrap();
    }
    let status = Command::new("iconutil")
        .args(["--convert", "icns", "--output"])
        .arg(icon_dir.join("Otofu.icns"))
        .arg(&iconset)
        .status()
        .expect("iconutil is part of macOS");
    assert!(status.success(), "iconutil failed");
    fs::remove_dir_all(&iconset).unwrap();

    // An .ico is a directory of images; Windows has read PNG entries since
    // Vista. A size of 256 is stored as 0 in the directory's one-byte field.
    let sizes = [16u32, 24, 32, 48, 64, 128, 256];
    let images: Vec<Vec<u8>> = sizes.iter().map(|&size| png(size)).collect();
    let mut ico = Vec::new();
    ico.extend([0, 0, 1, 0]);
    ico.extend((sizes.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * sizes.len() as u32;
    for (size, image) in sizes.iter().zip(&images) {
        let side = if *size == 256 { 0 } else { *size as u8 };
        ico.extend([side, side, 0, 0]);
        ico.extend(1u16.to_le_bytes());
        ico.extend(32u16.to_le_bytes());
        ico.extend((image.len() as u32).to_le_bytes());
        ico.extend(offset.to_le_bytes());
        offset += image.len() as u32;
    }
    for image in &images {
        ico.extend(image);
    }
    fs::write(icon_dir.join("otofu.ico"), ico).unwrap();
}
