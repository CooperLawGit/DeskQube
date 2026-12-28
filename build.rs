fn main() {
    println!("cargo:rerun-if-changed=widget.manifest");
    println!("cargo:rerun-if-changed=assets/DeskQube.ico");
    println!("cargo:rerun-if-changed=THIRD-PARTY-NOTICES.txt");
    println!("cargo:rerun-if-changed=widget.rc");
    embed_resource::compile("widget.rc", embed_resource::NONE)
        .manifest_required()
        .unwrap();
}
