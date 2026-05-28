//! Build script: derive the app icon from `logo.png`.
//! - Writes a small `icon64.png` into OUT_DIR (embedded at runtime as the window icon).
//! - On Windows, encodes `icon.ico` and embeds it into the .exe (Explorer / taskbar icon).

use std::path::Path;

fn main() {
    println!("cargo:rerun-if-changed=logo.png");
    let out = std::env::var("OUT_DIR").expect("OUT_DIR");
    let out = Path::new(&out);

    let logo = match image::open("logo.png") {
        Ok(img) => img.to_rgba8(),
        Err(e) => {
            println!("cargo:warning=logo.png not found ({e}); using a blank icon");
            let blank = image::RgbaImage::from_pixel(64, 64, image::Rgba([0, 0, 0, 0]));
            let _ = blank.save(out.join("icon64.png"));
            return;
        }
    };

    // Runtime window icon (small, embedded via include_bytes!).
    let icon64 = image::imageops::resize(&logo, 64, 64, image::imageops::FilterType::Lanczos3);
    if let Err(e) = icon64.save(out.join("icon64.png")) {
        println!("cargo:warning=failed to write icon64.png: {e}");
    }

    // Windows .exe resource icon (Explorer / taskbar).
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let icon256 = image::imageops::resize(&logo, 256, 256, image::imageops::FilterType::Lanczos3);
        let ico_path = out.join("icon.ico");
        match icon256.save(&ico_path) {
            Ok(()) => {
                let mut res = winresource::WindowsResource::new();
                res.set_icon(ico_path.to_str().unwrap());
                if let Err(e) = res.compile() {
                    println!("cargo:warning=winresource embed failed: {e}");
                }
            }
            Err(e) => println!("cargo:warning=failed to encode icon.ico: {e}"),
        }
    }
}
