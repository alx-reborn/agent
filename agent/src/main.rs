mod account;
mod agent;
mod connect;
mod protocol;
mod providers;
mod report;
mod service;
mod session;
mod stats;
mod store;
mod update;
mod url;

use std::{
    io::{self, IsTerminal},
    process::{Command, ExitCode},
};

const USAGE: &str = "usage: alx login <central-url>   (the node token is read from stdin)
       alx run                   stay connected to the Central, updating itself
       alx service install       run it in the background, also after a reboot
       alx service remove
       alx account add <name> [--provider <id>]
                             store an API key, anthropic by default (read from stdin)
       alx account login <name>  log in with a subscription, using the agent's /login
       alx account check <name>  tell if each credential of the account is ok
       alx account list
       alx account remove <name>
       alx agent run <account> [-- <agent arguments>]
       alx update                install the newest release
       alx --version";

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let result = match words[..] {
        ["login", address] => login(address),
        ["run"] => store::load().and_then(|node| connect::run(&node)),
        ["account", "add", name, ref rest @ ..] => add_account(name, rest),
        ["account", "login", name] => return finish(agent::login(name)),
        ["account", "check", name] => agent::check(name),
        ["account", "list"] => {
            account::list().map(|lines| lines.iter().for_each(|l| println!("{l}")))
        }
        ["account", "remove", name] => account::remove(name),
        ["agent", "run", ref rest @ ..] => match agent::parse(rest) {
            Some((name, args)) => return finish(agent::run(name, &args)),
            None => {
                eprintln!("{USAGE}");
                return ExitCode::from(2);
            }
        },
        ["update"] => update::update(),
        ["service", "install"] => service::install(),
        ["service", "remove"] => service::remove(),
        ["--version"] => {
            println!("alx {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    finish(result.map(|()| ExitCode::SUCCESS))
}

fn finish(result: Result<ExitCode, String>) -> ExitCode {
    result.unwrap_or_else(|message| {
        eprintln!("error: {message}");
        ExitCode::FAILURE
    })
}

fn add_account(name: &str, rest: &[&str]) -> Result<(), String> {
    let provider =
        account::parse_provider(rest).ok_or("usage: alx account add <name> [--provider <id>]")?;
    providers::check(provider)?;
    let key = read_secret(&format!("{provider} API key"))?;
    if !account::valid_key(&key) {
        return Err("the key must be one line of visible ASCII, not starting with ! or $".into());
    }
    println!("saved {}", account::add(name, provider, &key)?.display());
    Ok(())
}

fn login(address: &str) -> Result<(), String> {
    let central = url::parse(address)?;
    if central.exposed {
        eprintln!("warning: plain http sends the token unencrypted; use https");
    }
    let token = read_secret("node token")?;
    let path = store::save(&store::Node {
        url: address.to_string(),
        token,
    })?;
    println!("saved {}", path.display());
    Ok(())
}

fn read_secret(what: &str) -> Result<String, String> {
    let stdin = io::stdin();
    // Typed by hand: do not show it on screen.
    let typed = stdin.is_terminal();
    if typed {
        eprint!("{what}: ");
        let _ = Command::new("stty").arg("-echo").status();
    }
    let mut line = String::new();
    let read = stdin.read_line(&mut line);
    if typed {
        let _ = Command::new("stty").arg("echo").status();
        eprintln!();
    }
    read.map_err(|e| format!("cannot read the {what}: {e}"))?;
    let token = line.trim();
    if token.is_empty() || !token.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(format!(
            "the {what} must be one line of visible ASCII characters"
        ));
    }
    Ok(token.to_string())
}
