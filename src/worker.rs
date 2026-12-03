//! Background thread that owns the HTTP client, so the UI never blocks.

use crate::api::{Client, Result};
use serde_json::Value;
use std::sync::mpsc::{Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

pub enum Cmd {
    Refresh,
    Log,
    System,
    PageIndex,
    Page(String),
    Rest(String),
    Put { path: String, body: Value, ok: String },
    Post { path: String, body: Value, ok: String },
    Delete { path: String, ok: String },
    Reboot,
}

#[derive(Default)]
pub struct Snapshot {
    pub overview: Value,
    pub box_: Value,
    pub devices: Vec<Value>,
    pub forwards: Value,
    pub wlan: Value,
}

pub enum Msg {
    Snapshot(Box<Snapshot>),
    Log(Value),
    System { eco: Value, led: Value, energy: Value, cable: Value },
    PageIndex(Vec<(String, String, String)>),
    Page(String, Value),
    Rest(String, Value),
    /// A write succeeded – show message and refresh.
    Done(String),
    Error(String),
    Reboot(String),
    RebootFinished(bool),
}

pub fn spawn(mut c: Client, rx: Receiver<Cmd>, tx: Sender<Msg>) {
    thread::spawn(move || {
        while let Ok(cmd) = rx.recv() {
            let res: Result<()> = (|| {
                match cmd {
                    Cmd::Refresh => {
                        let multi = c.get("multi?ui=box,landevice,forwardrules,wlan")?;
                        let r = |k: &str| multi.get(k).and_then(|v| v.get("result")).cloned().unwrap_or(Value::Null);
                        let devices = r("landevice")
                            .get("landevice")
                            .and_then(Value::as_array)
                            .cloned()
                            .unwrap_or_default();
                        let overview = c.page("overview", &[]).unwrap_or(Value::Null);
                        let _ = tx.send(Msg::Snapshot(Box::new(Snapshot {
                            overview: overview.get("data").cloned().unwrap_or(Value::Null),
                            box_: r("box"),
                            devices,
                            forwards: r("forwardrules"),
                            wlan: r("wlan"),
                        })));
                    }
                    Cmd::Log => {
                        let v = c.page("log", &[])?;
                        let _ = tx.send(Msg::Log(v.pointer("/data/log").cloned().unwrap_or(Value::Null)));
                    }
                    Cmd::System => {
                        let d = |v: Value| v.get("data").cloned().unwrap_or(Value::Null);
                        let eco = d(c.page("ecoStat", &[])?);
                        let led = d(c.page("led", &[]).unwrap_or(Value::Null));
                        let energy = d(c.page("energy", &[]).unwrap_or(Value::Null));
                        let cable = d(c.page("docOv", &[]).unwrap_or(Value::Null));
                        let _ = tx.send(Msg::System { eco, led, energy, cable });
                    }
                    Cmd::PageIndex => {
                        let _ = tx.send(Msg::PageIndex(c.page_index()?));
                    }
                    Cmd::Page(pid) => {
                        let v = c.page(&pid, &[])?;
                        let _ = tx.send(Msg::Page(pid, v));
                    }
                    Cmd::Rest(obj) => {
                        let v = c.get(&obj)?;
                        let _ = tx.send(Msg::Rest(obj, v));
                    }
                    Cmd::Put { path, body, ok } => {
                        c.put(&path, &body)?;
                        let _ = tx.send(Msg::Done(ok));
                    }
                    Cmd::Post { path, body, ok } => {
                        c.post(&path, &body)?;
                        let _ = tx.send(Msg::Done(ok));
                    }
                    Cmd::Delete { path, ok } => {
                        c.delete(&path)?;
                        let _ = tx.send(Msg::Done(ok));
                    }
                    Cmd::Reboot => reboot(&mut c, &tx)?,
                }
                Ok(())
            })();
            if let Err(e) = res {
                let _ = tx.send(Msg::Error(e.0));
            }
        }
        c.logout();
    });
}

fn reboot(c: &mut Client, tx: &Sender<Msg>) -> Result<()> {
    let say = |s: &str| {
        let _ = tx.send(Msg::Reboot(s.to_string()));
    };
    say("sending restart request…");
    c.reboot()?;
    let start = Instant::now();
    say("restart accepted – waiting for the box to go down…");
    while c.reachable() && start.elapsed() < Duration::from_secs(90) {
        thread::sleep(Duration::from_secs(2));
    }
    say("box is restarting – waiting for it to come back (usually 2–4 min)…");
    loop {
        thread::sleep(Duration::from_secs(3));
        let t = start.elapsed().as_secs();
        if c.reachable() {
            break;
        }
        if t > 600 {
            say("box did not come back within 10 minutes");
            let _ = tx.send(Msg::RebootFinished(false));
            return Ok(());
        }
        say(&format!("box is restarting – {}:{:02} elapsed…", t / 60, t % 60));
    }
    say("box answers again – logging in…");
    // web server comes up a bit before login works
    for _ in 0..20 {
        if c.login().is_ok() {
            let _ = tx.send(Msg::RebootFinished(true));
            return Ok(());
        }
        thread::sleep(Duration::from_secs(3));
    }
    c.login()?;
    let _ = tx.send(Msg::RebootFinished(true));
    Ok(())
}
