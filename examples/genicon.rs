#[path = "../src/icon.rs"]
mod icon;

fn main() {
    std::fs::create_dir_all("assets").unwrap();
    std::fs::write("assets/autooff.ico", icon::make_ico(&[16, 24, 32, 48, 64, 128, 256])).unwrap();
    println!("assets/autooff.ico ditulis");
}
