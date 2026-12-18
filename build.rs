fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/autooff.ico");
        res.set("ProductName", "AutoOff");
        res.set("FileDescription", "AutoOff - matikan PC setelah download selesai");
        res.compile().expect("gagal menyematkan ikon");
    }
}
