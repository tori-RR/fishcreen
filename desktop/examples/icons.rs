use ico::{IconDir, IconDirEntry, IconImage, ResourceType};
use resvg::{tiny_skia, usvg};
use std::{
    fs::{self, File},
    path::PathBuf,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .ok_or("expected output directory")?,
    );
    fs::create_dir_all(&out)?;
    let source = include_str!("../../assets/fishcreen.svg");
    let tree = usvg::Tree::from_str(source, &usvg::Options::default())?;
    render_icon(&tree, &out, "fishcreen", true)?;
    // Lift the unlit panel and rim against dark surfaces, keeping the blue display.
    let dark = source
        .replace("#4b5358", "#e3ebef")
        .replace("#2d3338", "#b4c0c7")
        .replace("#1c2226", "#8998a2")
        .replace("#141a1e", "#bac6cc")
        .replace("#242c31", "#96a6ae")
        .replace("#141a1f", "#9ed4ea")
        .replace("#263239", "#6ba6bf");
    let tree = usvg::Tree::from_str(&dark, &usvg::Options::default())?;
    render_icon(&tree, &out, "fishcreen-dark", false)
}

fn render_icon(
    tree: &usvg::Tree,
    out: &std::path::Path,
    name: &str,
    export_png: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut icon = IconDir::new(ResourceType::Icon);
    for side in [16, 24, 32, 48, 64, 256, 512] {
        let mut pixels = tiny_skia::Pixmap::new(side, side).ok_or("invalid icon dimensions")?;
        let scale = side as f32 / tree.size().width();
        resvg::render(
            tree,
            tiny_skia::Transform::from_scale(scale, scale),
            &mut pixels.as_mut(),
        );
        let png = pixels.encode_png()?;
        if side == 512 {
            if export_png {
                fs::write(out.join("fishcreen.png"), png)?;
            }
        } else {
            let image = IconImage::read_png(std::io::Cursor::new(png))?;
            icon.add_entry(IconDirEntry::encode(&image)?);
        }
    }
    icon.write(File::create(out.join(format!("{name}.ico")))?)?;
    Ok(())
}
