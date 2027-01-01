use std::fmt::Write;

fn main() {
    // 5.2.0-alpha.1 is shown as 5.02-alpha.1.
    let env = |name| std::env::var(name).unwrap();
    let mut version = format!(
        "{}.{:0>2}",
        env("CARGO_PKG_VERSION_MAJOR"),
        env("CARGO_PKG_VERSION_MINOR")
    );
    if env("CARGO_PKG_VERSION_PATCH") != "0" {
        write!(version, ".{}", env("CARGO_PKG_VERSION_PATCH")).unwrap();
    }
    if !env("CARGO_PKG_VERSION_PRE").is_empty() {
        write!(version, "-{}", env("CARGO_PKG_VERSION_PRE")).unwrap();
    }
    println!("cargo::rustc-env=VIRTMUS_VERSION={version}");
    let config = slint_build::CompilerConfiguration::new()
        .with_style("fluent-light".into());
    slint_build::compile_with_config("ui/main.slint", config).unwrap();
    #[cfg(windows)]
    winresource::WindowsResource::new()
        .set_icon("../packaging/windows/virtmus.ico")
        .set("ProductName", "VirtMus")
        .set("ProductVersion", &version)
        .set("FileVersion", &version)
        .compile()
        .unwrap();
}
