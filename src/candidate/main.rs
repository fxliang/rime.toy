#![windows_subsystem = "windows"]

fn main() {
    if let Err(error) = rime_toy::candidate::run() {
        eprintln!("candidate UI: {error}");
        std::process::exit(1);
    }
}
