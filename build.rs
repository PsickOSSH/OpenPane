//! Donne à openpane.exe son icône (visible dans l'Explorateur et les raccourcis).

fn main() {
    println!("cargo:rerun-if-changed=assets/app.ico");
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/app.ico");
        if let Err(e) = res.compile() {
            println!("cargo:warning=icône non intégrée au fichier .exe : {e}");
        }
    }
}
