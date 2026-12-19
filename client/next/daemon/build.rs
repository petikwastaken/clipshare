// App icon inside clipshare.exe (resource 1): Start menu and desktop shortcuts,
// Explorer and the large icon of the summary notification.
fn main() {
    println!("cargo:rerun-if-changed=clipshare.rc");
    println!("cargo:rerun-if-changed=../ui/icons/icon.ico");
    embed_resource::compile("clipshare.rc", embed_resource::NONE).manifest_optional().unwrap();
}
