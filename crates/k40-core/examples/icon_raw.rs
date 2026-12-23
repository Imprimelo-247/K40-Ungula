//! Writes the application icon as raw RGBA (width, height, bytes) for the
//! packaging scripts. Usage: `cargo run -p k40-core --example icon_raw -- <out.raw> <size>`
fn main() {
    let mut args = std::env::args().skip(1);
    let out = args.next().expect("output path");
    let size: u32 = args
        .next()
        .map(|s| s.parse().expect("size"))
        .unwrap_or(256);
    let svg = std::fs::read("crates/k40-gui/assets/k40-ungula.svg").expect("icon svg");
    let (w, h, rgba) = k40_core::svg::render_icon(&svg, size).expect("render icon");
    let mut bytes = Vec::with_capacity(8 + rgba.len());
    bytes.extend_from_slice(&w.to_le_bytes());
    bytes.extend_from_slice(&h.to_le_bytes());
    bytes.extend_from_slice(&rgba);
    std::fs::write(&out, bytes).expect("write raw icon");
    println!("{}x{} -> {}", w, h, out);
}
