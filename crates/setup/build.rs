include!("../app/icon_res.rs");

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../app/icon_res.rs");
    embed_icon();

    let manifest = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    let profile = std::env::var("PROFILE").unwrap_or_else(|_| "release".into());
    let target_root = std::env::var_os("CARGO_TARGET_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::Path::new(&manifest).join("../../target"));
    let target_dir = target_root.join(&profile);
    let app_bin = target_dir.join("winos.exe");
    let guard_bin = target_dir.join("winos-guard.exe");

    println!("cargo:rerun-if-changed={}", app_bin.display());
    println!("cargo:rerun-if-changed={}", guard_bin.display());

    let out_dir = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let fonts_dir = std::path::Path::new(&manifest).join("../../assets/fonts");
    let mut font_entries = String::new();
    for name in [
        "Inter-Regular.ttf",
        "Inter-Medium.ttf",
        "Inter-SemiBold.ttf",
        "Inter-Bold.ttf",
        "Inter-LICENSE.txt",
    ] {
        let fp = fonts_dir.join(name);
        println!("cargo:rerun-if-changed={}", fp.display());
        if fp.exists() {
            let abs = fp.canonicalize().unwrap_or(fp);
            font_entries.push_str(&format!("    (\"{name}\", include_bytes!(r#\"{}\"#)),\n", abs.display()));
        }
    }

    let payload = if app_bin.exists() && guard_bin.exists() {
        format!(
            "pub const APP_BYTES: &[u8] = include_bytes!(r#\"{}\"#);\npub const GUARD_BYTES: &[u8] = include_bytes!(r#\"{}\"#);\npub const FONTS: &[(&str, &[u8])] = &[\n{font_entries}];\n",
            app_bin.canonicalize().unwrap_or(app_bin).display(),
            guard_bin.canonicalize().unwrap_or(guard_bin).display(),
        )
    } else {
        format!("pub const APP_BYTES: &[u8] = &[];\npub const GUARD_BYTES: &[u8] = &[];\npub const FONTS: &[(&str, &[u8])] = &[\n{font_entries}];\n")
    };
    std::fs::write(out_dir.join("payload.rs"), payload).expect("gagal menulis payload.rs");
}
