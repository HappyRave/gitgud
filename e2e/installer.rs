fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let log = std::env::var_os("GITGUD_E2E_INSTALLED").expect("GITGUD_E2E_INSTALLED");
    std::fs::write(log, args.join(" ")).expect("write the arguments down");
}
