// Puts the logo on MXN.exe.
fn main() {
    println!("cargo:rerun-if-changed=icon.ico");
    let mut res = winresource::WindowsResource::new();
    res.set_icon("icon.ico");
    res.compile().expect("could not add the icon");
}
