// App icon inside clipshare.exe (resource 1): Start menu and desktop shortcuts,
// Explorer and the large icon of the summary notification.
fn main() {
    // The Visual C++ runtime goes into the exe: a fresh Windows does not have VCRUNTIME140.dll.
    static_vcruntime::metabuild();
    println!("cargo:rerun-if-changed=clipshare.rc");
    println!("cargo:rerun-if-changed=../ui/icons/icon.ico");
    embed_resource::compile("clipshare.rc", embed_resource::NONE).manifest_optional().unwrap();
}
