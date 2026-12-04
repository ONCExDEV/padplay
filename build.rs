//! Zet het PadPlay-logo als icoon in de .exe (Verkenner, bureaublad, taakbalk).
//! Het logo wordt getekend door `src/logo.rs`, hetzelfde bestand als het vensterpictogram.

#[path = "src/logo.rs"]
#[allow(dead_code)]
mod logo;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/logo.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let ico = out.join("padplay.ico");
    std::fs::write(&ico, logo::ico(&[16, 20, 24, 32, 40, 48, 64, 128, 256])).expect("icoon schrijven");
    let rc = out.join("padplay.rc");
    let ico_path = ico.display().to_string().replace('\\', "\\\\");
    std::fs::write(&rc, format!("1 ICON \"{ico_path}\"\n")).expect("resourcebestand schrijven");
    embed_resource::compile(&rc, embed_resource::NONE).manifest_optional().expect("icoon in de .exe zetten");
}
