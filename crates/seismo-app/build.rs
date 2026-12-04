//! Compiles the `.slint` UI files into Rust code at build time.

fn main() {
    // The "fluent" style follows the Windows light or dark app theme. It only affects the few
    // standard widgets Seismo uses (scroll bars, menus); Seismo draws everything else.
    let config = slint_build::CompilerConfiguration::new().with_style("fluent".into());
    slint_build::compile_with_config("ui/app.slint", config).expect("the Slint UI compiles");
}
