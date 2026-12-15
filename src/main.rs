//! Point d'entrée de l'application Seamless V2.

fn main() {
    if let Err(error) = seamless::ui::run() {
        eprintln!("Seamless n'a pas pu démarrer : {error}");
        std::process::exit(1);
    }
}
