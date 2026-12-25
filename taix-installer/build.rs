fn main() {
    println!("cargo:rerun-if-changed=resources/taix-installer.rc");
    println!("cargo:rerun-if-changed=resources/taix-installer.exe.manifest");
    println!("cargo:rerun-if-changed=resources/app_icon.ico");

    #[cfg(target_os = "windows")]
    {
        let resources_dir = std::path::PathBuf::from(
            std::env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR not set"),
        )
        .join("resources");

        embed_resource::compile(
            resources_dir.join("taix-installer.rc"),
            embed_resource::ParamsIncludeDirs([resources_dir]),
        )
        .manifest_required()
        .expect("failed to embed installer resources (icon and UAC manifest)");
    }
}
