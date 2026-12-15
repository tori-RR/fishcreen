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
    let tree = usvg::Tree::from_data(
        include_bytes!("../../assets/fishcreen.svg"),
        &usvg::Options::default(),
    )?;
    let mut icon = IconDir::new(ResourceType::Icon);
    for side in [16, 24, 32, 48, 64, 256, 512] {
        let mut pixels = tiny_skia::Pixmap::new(side, side).ok_or("invalid icon dimensions")?;
        let scale = side as f32 / tree.size().width();
        resvg::render(
            &tree,
            tiny_skia::Transform::from_scale(scale, scale),
            &mut pixels.as_mut(),
        );
        let png = pixels.encode_png()?;
        if side == 512 {
            fs::write(out.join("fishcreen.png"), png)?;
        } else {
            let image = IconImage::read_png(std::io::Cursor::new(png))?;
            icon.add_entry(IconDirEntry::encode(&image)?);
        }
    }
    icon.write(File::create(out.join("fishcreen.ico"))?)?;
    Ok(())
}
