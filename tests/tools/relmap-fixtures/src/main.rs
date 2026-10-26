fn main() -> std::process::ExitCode {
    relmap_fixtures::run(std::env::args_os().skip(1).collect()).into()
}
