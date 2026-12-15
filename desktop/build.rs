fn main() {
    println!("cargo:rerun-if-changed=../assets/fishcreen.ico");
    println!("cargo:rerun-if-changed=../assets/fishcreen-dark.ico");
    println!("cargo:rerun-if-changed=fishcreen.rc");
    embed_resource::compile("fishcreen.rc", embed_resource::NONE)
        .manifest_required()
        .expect("compile fishcreen Windows resources");
}
