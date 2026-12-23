//! Embeds the application icon and version data in the Windows executable.

fn main() {
    #[cfg(target_os = "windows")]
    {
        println!("cargo:rerun-if-changed=assets/k40-ungula.ico");
        println!("cargo:rerun-if-changed=assets/k40-ungula.rc");
        if let Err(e) = embed_resource::compile("assets/k40-ungula.rc", embed_resource::NONE)
            .manifest_required()
        {
            panic!("cannot embed the Windows resources: {}", e);
        }
    }
}
