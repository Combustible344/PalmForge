use palmforge_clipboard_broker::BrokerServer;
use std::net::TcpListener;
use std::path::PathBuf;
use std::process;

const DEFAULT_PORT: u16 = 47810;

fn print_help() {
    println!(
        "\
PalmForge clipboard broker

USAGE:
    palmforge-clipboard-broker.exe [OPTIONS]

OPTIONS:
    --port <PORT>   TCP listen port (default: {DEFAULT_PORT})
    --data <FILE>   persisted room container (default: palmforge-clipboard-broker.json)
    -h, --help      print this help

Self-hosted/trusted-use prototype: plain TCP, no authentication or TLS. Do not
expose this port directly to the public internet.
"
    );
}

fn main() {
    let mut port = DEFAULT_PORT;
    let mut data: Option<PathBuf> = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--port" => {
                let value = args.next().unwrap_or_else(|| {
                    eprintln!("error: --port requires a value");
                    process::exit(2);
                });
                port = value.parse().unwrap_or_else(|_| {
                    eprintln!("error: --port must be 0..=65535");
                    process::exit(2);
                });
            }
            "--data" => {
                let value = args.next().unwrap_or_else(|| {
                    eprintln!("error: --data requires a path");
                    process::exit(2);
                });
                data = Some(PathBuf::from(value));
            }
            "-h" | "--help" => {
                print_help();
                return;
            }
            other => {
                eprintln!("error: unknown argument: {other}");
                process::exit(2);
            }
        }
    }

    let listener = TcpListener::bind(("0.0.0.0", port)).unwrap_or_else(|error| {
        eprintln!("error: cannot listen on TCP port {port}: {error}");
        process::exit(1);
    });
    let data = data.unwrap_or_else(|| PathBuf::from("palmforge-clipboard-broker.json"));
    let data = if data.is_absolute() {
        data
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(data)
    };
    let server = BrokerServer::start(listener, data.clone()).unwrap_or_else(|error| {
        eprintln!("error: {}", error);
        process::exit(1);
    });
    println!("PalmForge clipboard broker");
    println!("Listen : {}", server.local_addr());
    println!("State  : {}", data.display());
    println!("Auth   : none (self-hosted/trusted networks only)");
    println!("Waiting for clipboard clients...");
    loop {
        std::thread::park();
    }
}

