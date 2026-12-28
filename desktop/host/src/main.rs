//! Explicit foreground sharing. Never install a service or print credentials to logs.
fn main() -> anyhow::Result<()> {
    // These are the same narrowly-scoped pipe helpers used by the service
    // and the host's Windows integration tests. Never dispatch installer or
    // service-management switches from this foreground binary.
    #[cfg(windows)]
    if matches!(
        std::env::args_os()
            .nth(1)
            .as_deref()
            .and_then(|s| s.to_str()),
        Some("--terminal" | "--capture-window")
    ) && let Some(code) = airhand_host::platform_command()
    {
        std::process::exit(code);
    }
    if !std::env::args_os()
        .skip(1)
        .eq([std::ffi::OsStr::new("--serve")])
    {
        println!(
            "Airhand host {}. Foreground sharing: airhand-host --serve",
            env!("CARGO_PKG_VERSION")
        );
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    anyhow::bail!("Use airhand --host for the macOS AppKit main loop.");
    #[cfg(not(target_os = "macos"))]
    {
        use std::io::IsTerminal;
        anyhow::ensure!(
            std::io::stdout().is_terminal() && std::io::stdin().is_terminal(),
            "foreground sharing requires an interactive terminal"
        );
        tracing_subscriber::fmt()
            .with_writer(std::io::stderr)
            .with_env_filter("warn")
            .init();
        airhand_host::enable_dpi_awareness();
        #[cfg(windows)]
        airhand_host::runtime::capture::ignore_gpu_preference();
        let runtime = tokio::runtime::Runtime::new()?;
        let result = runtime.block_on(serve());
        runtime.shutdown_timeout(std::time::Duration::from_secs(2));
        result
    }
}

#[cfg(not(target_os = "macos"))]
async fn serve() -> anyhow::Result<()> {
    use airhand_host::local::{InteractiveHost, LocalAction};
    use tokio::sync::mpsc;

    let (host, (controls, mut changes)) = InteractiveHost::start()?;
    let (send, mut commands) = mpsc::channel(4);
    std::thread::Builder::new()
        .name("host-console".into())
        .spawn(move || {
            for line in std::io::stdin().lines() {
                let Ok(line) = line else { break };
                if send.blocking_send(line).is_err() {
                    break;
                }
            }
        })?;
    let help = "Commands: codes, rotate <host:port|lan>, disconnect, quit (or Ctrl+C).";
    println!("{help}");
    let stop = shutdown();
    tokio::pin!(stop);
    loop {
        tokio::select! {
            _ = &mut stop => break,
            status = changes.changed() => {
                if status.is_err() { break; }
                let state = changes.borrow_and_update();
                let online = state.relays.iter().filter(|r| r.code.is_some()).count();
                let lan = match &state.lan {
                    None => "LAN off",
                    Some(lan) if lan.addresses.is_empty() => "LAN unavailable",
                    Some(_) => "LAN ready",
                };
                println!("{online}/{} relays online · {lan} · {} connected", state.relays.len(), state.connections);
            }
            line = commands.recv() => {
                let Some(line) = line else { break; };
                let action = match line.trim() {
                    "quit" => break,
                    "codes" => {
                        let state = changes.borrow();
                        if let Some(lan) = &state.lan {
                            for address in &lan.addresses {
                                println!("LAN   {address}   Pairing: {}", lan.pairing.as_deref().unwrap_or("locked or unavailable"));
                            }
                        }
                        if state.relays.is_empty() {
                            println!("No shared relays");
                        }
                        for relay in &state.relays {
                            println!("{}   Control: {}   Pairing: {}", relay.server,
                                relay.code.as_deref().unwrap_or("offline"),
                                relay.pairing.as_deref().unwrap_or("locked or unavailable"));
                        }
                        continue;
                    }
                    cmd if cmd.starts_with("rotate ") => {
                        let server = cmd["rotate ".len()..].trim();
                        let state = changes.borrow();
                        if !(server == airhand_link::lan::NAMESPACE && state.lan.is_some())
                            && !state.relays.iter().any(|r| r.server == server) {
                            eprintln!("Unknown endpoint. Use codes to list shared addresses.");
                            continue;
                        }
                        LocalAction::NewPairing(server.to_owned())
                    }
                    "disconnect" => LocalAction::DisconnectAll,
                    _ => {
                        println!("{help}");
                        continue;
                    }
                };
                if controls.try_send(action).is_err() {
                    eprintln!("Host busy or unavailable");
                }
            }
        }
    }
    drop(host);
    #[cfg(target_os = "linux")]
    airhand_clipboard::clipfiles::linux::shutdown();
    Ok(())
}

#[cfg(not(target_os = "macos"))]
async fn shutdown() -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut term = signal(SignalKind::terminate())?;
        let mut hup = signal(SignalKind::hangup())?;
        tokio::select! {
            _ = term.recv() => Ok(()),
            _ = hup.recv() => Ok(()),
            result = tokio::signal::ctrl_c() => result,
        }
    }
    #[cfg(windows)]
    tokio::select! {
        result = tokio::signal::ctrl_c() => result,
        () = airhand_host::winsvc::wait_for_service() => {
            eprintln!("Airhand is now installed as a service; stopping foreground sharing.");
            Ok(())
        }
    }
}
