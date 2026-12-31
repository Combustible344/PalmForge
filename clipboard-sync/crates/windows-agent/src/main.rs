use palmforge_clipboard_agent::{AgentConfig, ClipboardAgent};
use std::path::PathBuf;
use std::process;
use std::time::Duration;

fn default_data_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("PalmForge")
        .join("clipboard-agent")
}

fn print_help() {
    println!(
        "\
PalmForge standalone Windows clipboard agent

USAGE:
    palmforge-clipboard-agent.exe [OPTIONS]

OPTIONS:
    --service <HOST:PORT>   clipboard broker address (default: 127.0.0.1:47810)
    --room <NAME>           room container (default: default)
    --name <NAME>           device name shown to other clients (default: hostname)
    --data <DIR>            local state directory
    -h, --help              print this help

The agent is also embedded in PalmForge's host GUI. It is normally run through
that optional module, but this binary is useful for standalone or testing use.
"
    );
}

fn main() {
    let mut service = "127.0.0.1:47810".to_string();
    let mut room = "default".to_string();
    let mut name = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| "Windows PC".into());
    let mut data_dir = default_data_dir();
    let mut args = std::env::args().skip(1);
    while let Some(argument) = args.next() {
        let mut value = || {
            args.next().unwrap_or_else(|| {
                eprintln!("error: {argument} requires a value");
                process::exit(2);
            })
        };
        match argument.as_str() {
            "--service" => service = value(),
            "--room" => room = value(),
            "--name" => name = value(),
            "--data" => data_dir = PathBuf::from(value()),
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

    let agent = match ClipboardAgent::start(AgentConfig::new(service, room, name, data_dir)) {
        Ok(agent) => agent,
        Err(error) => {
            eprintln!("error: {error}");
            process::exit(1);
        }
    };
    println!("PalmForge clipboard agent is running. Press Ctrl+C to stop.");
    let mut previous_status = String::new();
    let mut previous_revision = u64::MAX;
    let mut previous_len = usize::MAX;
    loop {
        let snapshot = agent.snapshot();
        if snapshot.status != previous_status
            || snapshot.revision != previous_revision
            || snapshot.entries.len() != previous_len
        {
            println!(
                "[{}] {} | {} | room={} | {} 项",
                snapshot.device_name,
                snapshot.status,
                snapshot.service,
                snapshot.room,
                snapshot.entries.len()
            );
            previous_status = snapshot.status;
            previous_revision = snapshot.revision;
            previous_len = snapshot.entries.len();
        }
        std::thread::sleep(Duration::from_millis(700));
    }
}

