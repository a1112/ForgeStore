#[cfg(not(unix))]
fn main() {
    eprintln!("forge-store-ctl requires a Unix socket");
    std::process::exit(1);
}

#[cfg(unix)]
#[tokio::main(flavor = "current_thread")]
async fn main() {
    if let Err(error) = unix::run().await {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

#[cfg(unix)]
mod unix {
    use forge_store_core::{
        queue::Action, service_api::user_socket_path, store_client::StoreClient,
    };
    use serde::Serialize;
    use std::{error::Error, path::PathBuf};

    const USAGE: &str = "usage: forge-store-ctl [--socket ABSOLUTE_PATH] catalogue|snapshot\n       forge-store-ctl [--socket ABSOLUTE_PATH] enqueue APP_ID install|update|uninstall|rollback\n       forge-store-ctl [--socket ABSOLUTE_PATH] cancel|retry JOB_ID";

    pub async fn run() -> Result<(), Box<dyn Error>> {
        let arguments = std::env::args().skip(1).collect::<Vec<_>>();
        let (socket, command) = match arguments.as_slice() {
            [flag, path, tail @ ..] if flag == "--socket" => (Some(PathBuf::from(path)), tail),
            command => (None, command),
        };
        if matches!(command, [flag] if flag == "--help" || flag == "-h") {
            println!("{USAGE}");
            return Ok(());
        }
        let socket = match socket {
            Some(path) if path.is_absolute() => path,
            Some(_) => return Err("--socket requires an absolute path".into()),
            None => std::env::var_os("XDG_RUNTIME_DIR")
                .and_then(|value| user_socket_path(&PathBuf::from(value)))
                .ok_or("set an absolute XDG_RUNTIME_DIR or pass --socket")?,
        };
        let client = StoreClient::new(socket);
        match command {
            [op] if op == "catalogue" => print_json(&client.snapshot().await?.catalogue),
            [op] if op == "snapshot" => print_json(&client.snapshot().await?),
            [op, app, action] if op == "enqueue" => {
                let action: Action = serde_json::from_value(action.as_str().into())
                    .map_err(|_| "action must be install, update, uninstall or rollback")?;
                print_json(&client.enqueue(app, action).await?)
            }
            [op, job] if op == "cancel" => print_json(&client.cancel(job).await?),
            [op, job] if op == "retry" => print_json(&client.retry(job).await?),
            _ => Err(USAGE.into()),
        }
    }

    fn print_json(value: &impl Serialize) -> Result<(), Box<dyn Error>> {
        println!("{}", serde_json::to_string(value)?);
        Ok(())
    }
}
