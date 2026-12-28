fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(torogao_sim2freeze::cli::main(&argv));
}
