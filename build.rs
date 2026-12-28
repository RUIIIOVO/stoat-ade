use std::{env, fs, io, path::PathBuf};

fn main() -> io::Result<()> {
    println!("cargo:rerun-if-changed=design/assets/icons.js");
    println!("cargo:rerun-if-changed=assets/logo/windows/stoat.ico");

    // Use only the vector symbols from the design. No JS is shipped or evaluated.
    let sprite = fs::read_to_string("design/assets/icons.js")?;
    let mut icons =
        String::from("fn svg(name: &str) -> Option<&'static str> { Some(match name {\n");
    for symbol in sprite.split("<symbol id=\"i-").skip(1) {
        let (name, body) = symbol.split_once('"').expect("symbol id");
        if name == "pair" {
            continue; // Prototype-only pairing code.
        }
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
