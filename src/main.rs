use std::io::{self, Write};
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut stdout = io::stdout();
    let mut stderr = io::stderr();

    let code = match winz::cli::parse_args(args) {
        Ok(command) => winz::cli::run(command, &mut stdout, &mut stderr),
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}\n\nRun `winz --help` for usage.");
            winz::cli::EXIT_USAGE
        }
    };

    ExitCode::from(code)
}
