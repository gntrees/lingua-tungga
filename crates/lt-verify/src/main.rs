// Standalone binary for the lt-verify crate; `lt verify` calls the same entry.
fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(lt_verify::cli::run(&argv));
}
