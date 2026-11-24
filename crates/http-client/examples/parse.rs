//! Prints what the parser makes of an `.http` file.
//!
//! ```text
//! cargo run -p ferrule-http-client --example parse -- fixtures/http/basic.http
//! cargo run -p ferrule-http-client --example parse -- fixtures/http/basic.http dev
//! ```
//!
//! With an environment name it also reads `http-client.env.json` (and the
//! private file, if it exists) from the folder of the `.http` file and shows
//! the first request with its variables replaced.
#![allow(clippy::print_stdout, clippy::print_stderr)]

use std::path::Path;
use std::process::ExitCode;

use ferrule_http_client::{
    ENV_FILE, Environments, PRIVATE_ENV_FILE, Scope, dump, parse, parse_env_file,
};

fn read_env(dir: &Path, name: &str) -> Option<ferrule_http_client::EnvFile> {
    let text = std::fs::read_to_string(dir.join(name)).ok()?;
    match parse_env_file(&text) {
        Ok(file) => Some(file),
        Err(error) => {
            eprintln!("{name}: {error}");
            None
        }
    }
}

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let Some(path) = args.next() else {
        eprintln!("usage: parse <file.http> [environment]");
        return ExitCode::from(2);
    };
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) => {
            eprintln!("{path}: {error}");
            return ExitCode::from(2);
        }
    };
    let file = parse(&text);
    print!("{}", dump(&file));

    if let Some(environment) = args.next() {
        let dir = Path::new(&path).parent().unwrap_or_else(|| Path::new("."));
        let environments =
            Environments::new(read_env(dir, ENV_FILE), read_env(dir, PRIVATE_ENV_FILE));
        println!("environments: {:?}", environments.names());
        let selected = environments.environment(&environment);
        if selected.is_none() {
            eprintln!("no environment named '{environment}'");
        }
        if let Some(request) = file.requests.first() {
            let scope = Scope::for_request(&file, request, selected.as_ref());
            let resolved = request.resolve(&scope);
            println!("first request, variables replaced:");
            println!("  {} {}", resolved.method, resolved.url);
            for (name, value) in &resolved.headers {
                println!("  {name}: {value}");
            }
            for missing in &resolved.unresolved {
                println!(
                    "  unresolved: {{{{{}}}}} on line {}",
                    missing.name, missing.line
                );
            }
        }
    }
    if file.has_errors() {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}
