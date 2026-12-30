// The Visual C++ runtime goes into the exe: a fresh Windows does not have VCRUNTIME140.dll.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    static_vcruntime::metabuild();
}
