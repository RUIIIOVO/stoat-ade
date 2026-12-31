use std::{env, fs, io, path::PathBuf};

fn main() -> io::Result<()> {
    println!("cargo:rerun-if-changed=design/assets/icons.svg");
    println!("cargo:rerun-if-changed=assets/logo/windows/stoat.ico");

    // Use only the vector symbols from the design. Keep symbol geometry shared with iOS.
    let sprite = fs::read_to_string("design/assets/icons.svg")?;
    let mut icons =
        String::from("fn svg(name: &str) -> Option<&'static str> { Some(match name {\n");
    for symbol in sprite.split("<symbol id=\"i-").skip(1) {
        let (name, body) = symbol.split_once('"').expect("symbol id");
        let (body, _) = body.split_once("</symbol>").expect("end of SVG symbol");
        let mut data = format!("<svg xmlns=\"http://www.w3.org/2000/svg\"{body}</svg>");
        match name {
            "arrow-up" => data = data.replace("stroke-width=\"2\"", "stroke-width=\"2.4\""),
            "stop" => data = data.replace("fill=\"none\"", "fill=\"currentColor\""),
            "pi" => {
                let mut active = data.clone();
                for (key, color) in [
                    ("coral", "#f09082"),
                    ("blue", "#4d9abf"),
                    ("gold", "#f1be58"),
                ] {
                    let var = format!("var(--pi-{key}, currentColor)");
                    active = active.replace(&var, color);
                    data = data.replace(&var, "currentColor");
                }
                icons.push_str(&format!("\"pi-active\" => {active:?},\n"));
            }
            _ => {}
        }
        data = data.replace("currentColor", "white");
        icons.push_str(&format!("{name:?} => {data:?},\n"));
    }
    let paint = kubai_icons::line::paint([255; 3]);
    for (name, icon) in [
        ("eye", kubai_icons::line::eye()),
        ("sidebar-folder", kubai_icons::line::folder()),
        ("sidebar-folder-open", kubai_icons::line::folder_open()),
        ("infinity", kubai_icons::line::infinity()),
    ] {
        let svg = icon
            .look(kubai_icons::line::Variant::Outline, 2.)
            .svg(&paint);
        icons.push_str(&format!("{name:?} => {svg:?},\n"));
    }
    // Kubai's needle starts 42° left of vertical and pivots around (12, 14).
    // Rotate only that layer so every level retains the same dial and hub.
    let gauge = kubai_icons::line::gauge()
        .look(kubai_icons::line::Variant::Outline, 2.)
        .svg(&paint);
    let (dial, needle) = gauge
        .split_once(r#"<g data-l="needle">"#)
        .expect("Kubai gauge needle layer");
    for (name, angle) in [
        ("effort-off", -112),
        ("effort-minimal", -80),
        ("effort-low", -42),
        ("effort-medium", 0),
        ("effort-high", 30),
        ("effort-xhigh", 60),
        ("effort-max", 90),
        ("effort-ultra", 116),
        ("effort-auto", -20),
    ] {
        let rotation = angle + 42;
        let svg =
            format!(r#"{dial}<g data-l="needle" transform="rotate({rotation} 12 14)">{needle}"#);
        icons.push_str(&format!("{name:?} => {svg:?},\n"));
    }
    icons.push_str("_ => return None,\n}) }\n");
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("icons.rs"),
        icons,
    )?;

    if env::var_os("CARGO_CFG_WINDOWS").is_some() {
        winresource::WindowsResource::new()
            .set_icon("assets/logo/windows/stoat.ico")
            .set("FileDescription", "Stoat")
            .set("ProductName", "Stoat")
            .set("OriginalFilename", "Stoat.exe")
            .compile()?;
    }
    Ok(())
}
