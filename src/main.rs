use anyhow::Result;

fn main() -> Result<()> {
    kv_browser::app::KeyVaultBrowserApp::new().run()
}
