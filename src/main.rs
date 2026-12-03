mod api;
mod app;
mod json;
mod ui;
mod worker;

use api::{on, s, Client};
use ratatui::crossterm::event::{self, Event, KeyEventKind};
use serde_json::Value;
use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

const USAGE: &str = "\
fritztui – configure your FRITZ!Box from the terminal

USAGE
  fritztui                      start the TUI
  fritztui status               internet + box status
  fritztui devices              list network devices
  fritztui reboot [--yes]       restart the box
  fritztui get <object>         REST GET  /api/v0/generic/<object>
  fritztui put <path> '<json>'  REST PUT  /api/v0/generic/<path>
  fritztui page <pid>           data of a classic web UI page (data.lua)

CONFIG
  ~/.config/fritztui/config.json  {\"host\": \"192.168.178.1\", \"username\": null, \"password\": \"…\"}
  env: FRITZ_HOST, FRITZ_USER, FRITZ_PASSWORD (override the file)
";

struct Config {
    host: String,
    user: Option<String>,
    password: String,
}

fn config_path() -> PathBuf {
    dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("fritztui").join("config.json")
}

fn load_config() -> io::Result<Config> {
    let path = config_path();
    let file: Value = std::fs::read_to_string(&path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or(Value::Null);
    let env = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    let host = env("FRITZ_HOST")
        .or_else(|| file.get("host").and_then(Value::as_str).map(String::from))
        .unwrap_or_else(|| "fritz.box".into());
    let user = env("FRITZ_USER").or_else(|| file.get("username").and_then(Value::as_str).map(String::from));
    let password = match env("FRITZ_PASSWORD").or_else(|| file.get("password").and_then(Value::as_str).map(String::from)) {
        Some(p) => p,
        None => {
            let p = rpassword::prompt_password(format!("FRITZ!Box password for {host}: "))?;
            eprint!("Save to {} (readable only by you)? [y/N] ", path.display());
            io::stderr().flush()?;
            let mut ans = String::new();
            io::stdin().lock().read_line(&mut ans)?;
            if ans.trim().eq_ignore_ascii_case("y") {
                save_config(&host, user.as_deref(), &p)?;
            }
            p
        }
    };
    Ok(Config { host, user, password })
}

fn save_config(host: &str, user: Option<&str>, password: &str) -> io::Result<()> {
    let path = config_path();
    std::fs::create_dir_all(path.parent().unwrap())?;
    let body = serde_json::json!({"host": host, "username": user, "password": password});
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&path)?;
        f.write_all(serde_json::to_string_pretty(&body)?.as_bytes())?;
    }
    #[cfg(not(unix))]
    std::fs::write(&path, serde_json::to_string_pretty(&body)?)?;
    Ok(())
}

fn print_json(v: &Value) {
    println!("{}", serde_json::to_string_pretty(v).unwrap_or_default());
}

fn cli(c: &mut Client, args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    match args.first().map(String::as_str) {
        Some("get") if args.len() == 2 => print_json(&c.get(&args[1])?),
        Some("put") if args.len() == 3 => print_json(&c.put(&args[1], &serde_json::from_str(&args[2])?)?),
        Some("page") if args.len() == 2 => print_json(&c.page(&args[1], &[])?),
        Some("devices") => {
            let v = c.get("landevice")?;
            let mut devs: Vec<&Value> = api::arr(&v, "landevice").iter().collect();
            devs.sort_by_key(|d| {
                let ip: Vec<u32> = s(d, "ip").split('.').filter_map(|x| x.parse().ok()).collect();
                (ip.is_empty(), ip)
            });
            let mut out = io::stdout().lock();
            for d in devs {
                let r = writeln!(
                    out,
                    "{} {:<16} {:<18} {}",
                    if on(d, "active") { "●" } else { "○" },
                    s(d, "ip"),
                    s(d, "mac"),
                    app::dev_name(d)
                );
                if r.is_err() {
                    break; // e.g. piped into `head`
                }
            }
        }
        Some("status") => {
            let o = c.page("overview", &[])?;
            let d = o.get("data").cloned().unwrap_or(Value::Null);
            let fo = d.get("fritzos").cloned().unwrap_or(Value::Null);
            println!("{}  FRITZ!OS {}", s(&fo, "Productname"), s(&fo, "nspver"));
            if let Some(conn) = d.pointer("/internet/connections/0") {
                println!(
                    "internet: {}  ipv4 {}  ↓{} ↑{} kbit/s",
                    s(conn, "state"),
                    conn.pointer("/ipv4/ip").and_then(Value::as_str).unwrap_or("-"),
                    conn.get("downstream").cloned().unwrap_or_default(),
                    conn.get("upstream").cloned().unwrap_or_default()
                );
            }
        }
        Some("reboot") => {
            if !args.iter().any(|a| a == "--yes" || a == "-y") {
                eprint!("Restart the FRITZ!Box at {}? [y/N] ", c.host);
                io::stderr().flush()?;
                let mut ans = String::new();
                io::stdin().lock().read_line(&mut ans)?;
                if !ans.trim().eq_ignore_ascii_case("y") {
                    eprintln!("aborted");
                    return Ok(());
                }
            }
            c.reboot()?;
            println!("restart triggered – the box will be back in about 2–4 minutes");
        }
        _ => {
            print!("{USAGE}");
            std::process::exit(2);
        }
    }
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        print!("{USAGE}");
        return;
    }
    let cfg = match load_config() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("fritztui: {e}");
            std::process::exit(1);
        }
    };
    let mut client = Client::new(&cfg.host, cfg.user, &cfg.password);
    if let Err(e) = client.login() {
        eprintln!("fritztui: {e}");
        std::process::exit(1);
    }

    if !args.is_empty() {
        let r = cli(&mut client, &args);
        if args[0] != "reboot" {
            client.logout();
        }
        if let Err(e) = r {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
        return;
    }

    let product = client.product_name();
    let (host, user) = (client.host.clone(), client.user.clone());
    let (cmd_tx, cmd_rx) = mpsc::channel();
    let (msg_tx, msg_rx) = mpsc::channel();
    worker::spawn(client, cmd_rx, msg_tx);
    let mut app = app::App::new(cmd_tx, product, host, user);

    let mut term = ratatui::init();
    let res: io::Result<()> = (|| {
        while !app.quit {
            while let Ok(m) = msg_rx.try_recv() {
                app.on_msg(m);
            }
            app.tick();
            term.draw(|f| ui::draw(f, &mut app))?;
            if event::poll(Duration::from_millis(100))? {
                if let Event::Key(k) = event::read()? {
                    if k.kind == KeyEventKind::Press {
                        app.on_key(k);
                    }
                }
            }
        }
        Ok(())
    })();
    ratatui::restore();
    drop(app); // closes the channel → worker logs out
    std::thread::sleep(Duration::from_millis(150));
    if let Err(e) = res {
        eprintln!("fritztui: {e}");
    }
}
