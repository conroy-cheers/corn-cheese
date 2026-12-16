mod bowl;
#[cfg(not(target_arch = "wasm32"))]
mod continuum_app;
#[cfg(not(target_arch = "wasm32"))]
mod legacy;
#[cfg(not(target_arch = "wasm32"))]
fn main() -> anyhow::Result<()> {
    if std::env::args().any(|a| a == "--continuum") {
        continuum_app::run()
    } else if std::env::args().any(|a| a == "--legacy") {
        legacy::run()
    } else {
        bowl::run()
    }
}

#[cfg(target_arch = "wasm32")]
fn main() {
    std::panic::set_hook(Box::new(|panic| bowl::web_error(&panic.to_string())));
    wasm_bindgen_futures::spawn_local(async {
        if let Err(error) = bowl::run_web().await {
            bowl::web_error(&format!("{error:#}"));
        }
    });
}
