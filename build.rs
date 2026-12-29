fn main() {
    println!("cargo:rerun-if-changed=icon.ico");
    println!("cargo:rerun-if-changed=app.manifest");
    let mut r = winresource::WindowsResource::new();
    r.set_icon("icon.ico").set_manifest_file("app.manifest");
    r.set("ProductName", "Mine Context").set("FileDescription", "Mine Context");
    r.compile().expect("the icon and the manifest");
}
