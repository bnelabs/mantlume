fn main() {
    if let Err(error) = palikoi::run_cli(std::env::args_os().skip(1).collect()) {
        eprintln!("Palikoi: {error}");
        std::process::exit(1);
    }
}
