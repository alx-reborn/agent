//! `alxa`.

use std::ffi::OsString;
use std::process::Command;

fn main() {
    let aliases = pi_names(std::env::vars_os());
    if !aliases.is_empty() {
        restart_with(aliases);
    }
    pi_coding_agent::entry::run_main(alx_structures::STRUCTURES);
}

/// The `PI_*` copies still missing for the `ALXA_*` variables. The code reads only `PI_*`.
fn pi_names(vars: impl Iterator<Item = (OsString, OsString)>) -> Vec<(String, OsString)> {
    vars.filter_map(|(name, value)| {
        let pi = format!("PI_{}", name.to_str()?.strip_prefix("ALXA_")?);
        (std::env::var_os(&pi).as_ref() != Some(&value)).then_some((pi, value))
    })
    .collect()
}

/// Run this program again with `aliases` set: changing the own environment needs `unsafe`.
/// The copies are then in place, so it does not restart a second time.
fn restart_with(aliases: Vec<(String, OsString)>) -> ! {
    let failed = match std::env::current_exe() {
        Ok(program) => {
            let mut command = Command::new(program);
            command.args(std::env::args_os().skip(1)).envs(aliases);
            run(command)
        }
        Err(error) => error,
    };
    eprintln!("Error: cannot apply the ALXA_* variables: {failed}");
    std::process::exit(1);
}

/// Replace this process, so signals and the terminal stay with the program.
#[cfg(unix)]
fn run(mut command: Command) -> std::io::Error {
    std::os::unix::process::CommandExt::exec(&mut command)
}

#[cfg(not(unix))]
fn run(mut command: Command) -> std::io::Error {
    match command.status() {
        Ok(status) => std::process::exit(status.code().unwrap_or(1)),
        Err(error) => error,
    }
}
