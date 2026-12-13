mod bowl;
mod continuum_app;
mod legacy;
fn main() -> anyhow::Result<()> {
    if std::env::args().any(|a| a == "--bowl") {
        bowl::run()
    } else if std::env::args().any(|a| a == "--legacy") {
        legacy::run()
    } else {
        continuum_app::run()
    }
}
