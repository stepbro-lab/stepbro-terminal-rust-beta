use std::fmt::Write;
use std::path::Path;

fn main() {
    let icons = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/icons");
    println!("cargo:rerun-if-changed={}", icons.display());
    let mut names: Vec<String> = std::fs::read_dir(&icons)
        .expect("assets/icons")
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".svg"))
        .collect();
    names.sort();
    let mut out = String::from("const FILES: &[(&str, &[u8])] = &[\n");
    for name in names {
        let path = icons.join(&name).canonicalize().expect("icon path");
        let _ = writeln!(out, "    (\"icons/{name}\", include_bytes!({:?})),", path.display().to_string());
    }
    let images = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/images");
    println!("cargo:rerun-if-changed={}", images.display());
    for name in ["logo-light.png", "logo-dark.png"] {
        let path = images.join(name).canonicalize().expect("image path");
        let _ = writeln!(out, "    (\"images/{name}\", include_bytes!({:?})),", path.display().to_string());
    }
    out.push_str("];\n");
    std::fs::write(Path::new(&std::env::var("OUT_DIR").unwrap()).join("icons.rs"), out).expect("write icons.rs");

    // The Windows window, taskbar and shortcuts take their icon from resource 1 of the exe.
    println!("cargo:rerun-if-changed=app.rc");
    if let Err(err) = embed_resource::compile("app.rc", embed_resource::NONE).manifest_optional() {
        panic!("app icon: {err}");
    }
}
