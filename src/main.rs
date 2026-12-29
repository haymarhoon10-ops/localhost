pub mod cgi;
pub mod config;
pub mod http;
pub mod poller;
pub mod router;
pub mod server;
pub mod session;

use config::Config;
use server::Server;
use std::env;

fn main() {
    let args: Vec<String> = env::args().collect();
    let config_path = if args.len() > 1 {
        &args[1]
    } else {
        "config/default.conf"
    };

    println!("Loading configuration from '{}'...", config_path);
    let config = match Config::from_file(config_path) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("Configuration error: {}", e);
            std::process::exit(1);
        }
    };

    let mut server = match Server::new(config) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("Failed to initialize server: {}", e);
            std::process::exit(1);
        }
    };

    if let Err(e) = server.run() {
        eprintln!("Server fatal error: {}", e);
        std::process::exit(1);
    }
}
