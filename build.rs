fn main() {
    println!("cargo:rerun-if-changed=assets/sentinela.ico");

    #[cfg(windows)]
    {
        if std::env::var("CARGO_CFG_WINDOWS").is_ok() {
            let mut res = winresource::WindowsResource::new();
            res.set_icon("assets/sentinela.ico");
            res.set("ProductName", "Sentinela");
            res.set("FileDescription", "Sentinela — Central de Monitoramento");
            res.set("LegalCopyright", "Sentinela");
            if let Err(e) = res.compile() {
                panic!("Falha ao embutir ícone Windows (assets/sentinela.ico): {e}");
            }
        }
    }
}
