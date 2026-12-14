//! `content-gen`: the content generators (`content_kit::generate`).

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match content_kit::generate::run(&args) {
        Ok(true) => {}
        Ok(false) => std::process::exit(1),
        Err(e) => {
            eprintln!("content-gen: {e:#}");
            std::process::exit(2);
        }
    }
}
