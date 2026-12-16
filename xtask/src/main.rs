mod cli;
mod dist;
mod docs;
mod doctor;
mod install;
mod lsp_smoke;
mod process;
mod tasks;
mod workspace;

use std::process::ExitCode;

fn main() -> ExitCode {
    let parsed = cli::Cli::parse(std::env::args().skip(1));
    let cli = match parsed {
        Ok(cli) => cli,
        Err(error) => {
            eprintln!("xtask: {error}\n\n{}", cli::usage());
            return ExitCode::from(2);
        }
    };

    match tasks::execute(cli.command, cli.offline, cli.locked, cli.release) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("xtask: {error}");
            ExitCode::FAILURE
        }
    }
}
