fn main() {
    let ctx = git_provenance::Ctx::from_process();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = git_provenance::run(
        &ctx,
        &args,
        &mut std::io::stdin().lock(),
        &mut std::io::stdout().lock(),
        &mut std::io::stderr().lock(),
    );
    std::process::exit(code);
}
