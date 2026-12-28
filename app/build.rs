fn main() {
    let config = slint_build::CompilerConfiguration::new().with_style("fluent-light".into());
    slint_build::compile_with_config("ui/main.slint", config).unwrap();
    #[cfg(windows)]
    winresource::WindowsResource::new().set_icon("../packaging/windows/virtmus.ico").compile().unwrap();
}
