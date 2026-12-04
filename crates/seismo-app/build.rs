//! Compiles the `.slint` UI files into Rust code at build time.

fn main() {
    // The "fluent-light" style only affects the few standard widgets Seismo uses (the list
    // view's scroll bar); everything else is drawn by Seismo's own components.
    let config = slint_build::CompilerConfiguration::new().with_style("fluent-light".into());
    slint_build::compile_with_config("ui/app.slint", config).expect("the Slint UI compiles");
}
