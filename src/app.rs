//! Application state and key handling.

use crate::api::{arr, on, s};
use crate::json::{self, Row};
use crate::worker::{Cmd, Msg, Snapshot};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::widgets::{ListState, TableState};
use serde_json::{json, Value};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

pub const TABS: [&str; 8] = ["Overview", "Devices", "Port forwards", "Wi-Fi", "Event log", "System", "All pages", "Explorer"];
pub const T_OVERVIEW: usize = 0;
pub const T_DEVICES: usize = 1;
pub const T_FORWARDS: usize = 2;
pub const T_WIFI: usize = 3;
pub const T_LOG: usize = 4;
pub const T_SYSTEM: usize = 5;
pub const T_PAGES: usize = 6;
pub const T_EXPLORER: usize = 7;

pub const REST_OBJECTS: [&str; 10] =
    ["box", "landevice", "wlan", "forwardrules", "user", "ipv6", "dect", "telcfg", "vpn", "rights"];

pub const PROTOCOLS: [&str; 4] = ["TCP", "UDP", "ESP", "GRE"];

const AUTO_REFRESH: Duration = Duration::from_secs(20);

#[derive(Clone, Copy, PartialEq)]
pub enum Level {
    Info,
    Ok,
    Warn,
    Err,
}

pub enum Action {
    Rename(String),
    Block(String, bool),
    DeleteRule(String, String),
    RuleDesc(String),
    Exposed(Value, bool),
    Wifi(&'static str, &'static str, bool),
    Ssid,
    Psk,
    RestEdit { path: String, key: String },
    RestPut { path: String, key: String, value: String },
    OpenObject,
    Reboot,
}

pub struct ForwardForm {
    pub field: usize,
    pub desc: String,
    pub devices: Vec<(String, String)>, // (label, UID)
    pub dev: usize,
    pub proto: usize,
    pub port: String,
    pub endport: String,
    pub fwport: String,
}

pub enum Modal {
    Confirm { text: String, action: Action },
    Input { title: String, buf: String, masked: bool, action: Action },
    Info { title: String, text: String },
    Forward(ForwardForm),
    Help,
    Reboot { status: String, done: Option<bool>, started: Instant },
}

pub struct System {
    pub eco: Value,
    pub led: Value,
    pub energy: Value,
    pub cable: Value,
}

pub struct App {
    tx: Sender<Cmd>,
    pub product: String,
    pub host: String,
    pub user: String,
    pub tab: usize,
    pub quit: bool,
    pub snap: Snapshot,
    pub loaded: bool,
    pub busy: usize,
    pub status: (String, Level, Instant),
    pub modal: Option<Modal>,
    pub filter: String,
    pub filtering: bool,
    last_refresh: Instant,
    pending_add: Option<String>,
    // devices
    pub dev_state: TableState,
    pub show_offline: bool,
    // forwards
    pub fw_state: TableState,
    // wifi
    pub show_psk: bool,
    // log
    pub log: Vec<Value>,
    pub log_state: ListState,
    // system
    pub sys: Option<System>,
    // pages
    pub pages: Vec<(String, String, String)>,
    pub page_state: ListState,
    pub page_pid: String,
    pub page_rows: Vec<Row>,
    pub page_row_state: ListState,
    pub page_right: bool,
    // explorer
    pub rest_state: ListState,
    pub rest_obj: String,
    pub rest_root: Value,
    pub rest_rows: Vec<Row>,
    pub rest_row_state: ListState,
    pub rest_right: bool,
}

pub fn dev_name(d: &Value) -> &str {
    let f = s(d, "friendly_name");
    if f.is_empty() {
        s(d, "name")
    } else {
        f
    }
}

/// Pages whose mere loading might start something, or that only make sense
/// as an interactive wizard. Never loaded by the page browser.
pub fn unsafe_page(pid: &str, lua: &str) -> bool {
    let l = format!("{pid} {lua}").to_lowercase();
    pid == "cap"
        || [
            "reboot", "restore", "default", "import", "wiz", "assi", "update", "wps", "dsl_test", "dsldiag",
            "capture", "networkchange", "tfa", "isp_change", "boxmove", "logout", "no_password", "sso",
            "fax_send", "tr069", "support", "developer", "upload", "oauth", "diskcut", "aura_",
        ]
        .iter()
        .any(|w| l.contains(w))
}

fn nav(sel: Option<usize>, len: usize, key: KeyCode) -> Option<usize> {
    if len == 0 {
        return None;
    }
    let cur = sel.unwrap_or(0).min(len - 1);
    Some(match key {
        KeyCode::Up | KeyCode::Char('k') => cur.saturating_sub(1),
        KeyCode::Down | KeyCode::Char('j') => (cur + 1).min(len - 1),
        KeyCode::PageUp => cur.saturating_sub(15),
        KeyCode::PageDown => (cur + 15).min(len - 1),
        KeyCode::Home | KeyCode::Char('g') => 0,
        KeyCode::End | KeyCode::Char('G') => len - 1,
        _ => return sel.or(Some(0)),
    })
}

fn is_nav(k: KeyCode) -> bool {
    matches!(
        k,
        KeyCode::Up | KeyCode::Down | KeyCode::PageUp | KeyCode::PageDown | KeyCode::Home | KeyCode::End
    ) || matches!(k, KeyCode::Char('j' | 'k'))
}

impl App {
    pub fn new(tx: Sender<Cmd>, product: String, host: String, user: String) -> Self {
        let app = App {
            tx,
            product,
            host,
            user,
            tab: 0,
            quit: false,
            snap: Snapshot::default(),
            loaded: false,
            busy: 0,
            status: ("connected".into(), Level::Info, Instant::now()),
            modal: None,
            filter: String::new(),
            filtering: false,
            last_refresh: Instant::now(),
            pending_add: None,
            dev_state: TableState::default().with_selected(0),
            show_offline: true,
            fw_state: TableState::default().with_selected(0),
            show_psk: false,
            log: vec![],
            log_state: ListState::default().with_selected(Some(0)),
            sys: None,
            pages: vec![],
            page_state: ListState::default().with_selected(Some(0)),
            page_pid: String::new(),
            page_rows: vec![],
            page_row_state: ListState::default().with_selected(Some(0)),
            page_right: false,
            rest_state: ListState::default().with_selected(Some(0)),
            rest_obj: String::new(),
            rest_root: Value::Null,
            rest_rows: vec![],
            rest_row_state: ListState::default().with_selected(Some(0)),
            rest_right: false,
        };
        app.send(Cmd::Refresh);
        app
    }

    fn send(&self, c: Cmd) {
        let _ = self.tx.send(c);
    }

    fn cmd(&mut self, c: Cmd) {
        self.busy += 1;
        self.send(c);
    }

    pub fn say(&mut self, msg: impl Into<String>, lvl: Level) {
        self.status = (msg.into(), lvl, Instant::now());
    }

    fn refresh(&mut self) {
        self.last_refresh = Instant::now();
        self.cmd(Cmd::Refresh);
        match self.tab {
            T_LOG => self.cmd(Cmd::Log),
            T_SYSTEM => self.cmd(Cmd::System),
            T_EXPLORER if !self.rest_obj.is_empty() => self.cmd(Cmd::Rest(self.rest_obj.clone())),
            T_PAGES if !self.page_pid.is_empty() => self.cmd(Cmd::Page(self.page_pid.clone())),
            _ => {}
        }
    }

    pub fn tick(&mut self) {
        let rebooting = matches!(self.modal, Some(Modal::Reboot { done: None, .. }));
        if !rebooting && self.busy == 0 && self.last_refresh.elapsed() > AUTO_REFRESH {
            self.last_refresh = Instant::now();
            self.cmd(Cmd::Refresh);
            if self.tab == T_SYSTEM {
                self.cmd(Cmd::System);
            }
        }
    }

    // ------------------------------------------------------------------ worker messages
    pub fn on_msg(&mut self, m: Msg) {
        if !matches!(m, Msg::Reboot(_)) {
            self.busy = self.busy.saturating_sub(1);
        }
        match m {
            Msg::Snapshot(sn) => {
                self.snap = *sn;
                self.loaded = true;
                if let Some(desc) = self.pending_add.take() {
                    if !arr(&self.snap.forwards, "rule").iter().any(|r| s(r, "description") == desc) {
                        self.say(
                            "the box accepted the new rule but it does not show up – it may conflict with \
                             another rule or need 2FA; try the web UI",
                            Level::Warn,
                        );
                    }
                }
            }
            Msg::Log(v) => self.log = v.as_array().cloned().unwrap_or_default(),
            Msg::System { eco, led, energy, cable } => self.sys = Some(System { eco, led, energy, cable }),
            Msg::PageIndex(p) => {
                self.pages = p.into_iter().filter(|(pid, lua, _)| !unsafe_page(pid, lua)).collect();
            }
            Msg::Page(pid, v) => {
                self.page_pid = pid;
                self.page_rows = if v.is_null() {
                    vec![]
                } else {
                    json::flatten(v.get("data").unwrap_or(&v))
                };
                self.page_row_state.select(Some(0));
            }
            Msg::Rest(obj, v) => {
                self.rest_obj = obj;
                self.rest_rows = json::flatten(&v);
                self.rest_root = v;
                let n = self.rest_rows.len();
                let sel = self.rest_row_state.selected().unwrap_or(0).min(n.saturating_sub(1));
                self.rest_row_state.select(Some(sel));
            }
            Msg::Done(text) => {
                self.say(text, Level::Ok);
                self.refresh();
            }
            Msg::Error(e) => {
                if let Some(Modal::Reboot { status, done, .. }) = &mut self.modal {
                    if done.is_none() {
                        *status = format!("failed: {e}");
                        *done = Some(false);
                    }
                }
                self.say(e, Level::Err);
            }
            Msg::Reboot(text) => {
                if let Some(Modal::Reboot { status, .. }) = &mut self.modal {
                    *status = text;
                }
            }
            Msg::RebootFinished(ok) => {
                if let Some(Modal::Reboot { status, done, .. }) = &mut self.modal {
                    *done = Some(ok);
                    if ok {
                        *status = "FRITZ!Box is back online.".into();
                    }
                }
                if ok {
                    self.say("FRITZ!Box restarted successfully", Level::Ok);
                    self.refresh();
                }
            }
        }
    }

    // ------------------------------------------------------------------ selection helpers
    pub fn visible_devices(&self) -> Vec<&Value> {
        let f = self.filter.to_lowercase();
        let mut v: Vec<&Value> = self
            .snap
            .devices
            .iter()
            .filter(|d| self.show_offline || on(d, "active"))
            .filter(|d| {
                f.is_empty() || format!("{} {} {}", dev_name(d), s(d, "ip"), s(d, "mac")).to_lowercase().contains(&f)
            })
            .collect();
        v.sort_by_key(|d| (!on(d, "active"), dev_name(d).to_lowercase()));
        v
    }

    pub fn visible_log(&self) -> Vec<&Value> {
        let f = self.filter.to_lowercase();
        self.log.iter().filter(|e| f.is_empty() || s(e, "msg").to_lowercase().contains(&f)).collect()
    }

    pub fn visible_pages(&self) -> Vec<&(String, String, String)> {
        let f = self.filter.to_lowercase();
        self.pages
            .iter()
            .filter(|(p, l, r)| f.is_empty() || format!("{p} {l} {r}").to_lowercase().contains(&f))
            .collect()
    }

    pub fn device_label(&self, uid: &str) -> String {
        self.snap
            .devices
            .iter()
            .find(|d| s(d, "UID") == uid)
            .map(|d| dev_name(d).to_string())
            .unwrap_or_else(|| if uid.is_empty() { "-".into() } else { uid.into() })
    }

    fn sel_device(&self) -> Option<Value> {
        let v = self.visible_devices();
        self.dev_state.selected().and_then(|i| v.get(i)).map(|d| (*d).clone())
    }

    fn sel_rule(&self) -> Option<Value> {
        let rules = arr(&self.snap.forwards, "rule");
        self.fw_state.selected().and_then(|i| rules.get(i)).cloned()
    }

    fn filterable(&self) -> bool {
        matches!(self.tab, T_DEVICES | T_LOG | T_PAGES)
    }

    fn switch_tab(&mut self, t: usize) {
        if t == self.tab {
            return;
        }
        self.tab = t;
        self.filter.clear();
        self.filtering = false;
        match t {
            T_LOG => self.cmd(Cmd::Log),
            T_SYSTEM => self.cmd(Cmd::System),
            T_PAGES if self.pages.is_empty() => self.cmd(Cmd::PageIndex),
            T_EXPLORER if self.rest_obj.is_empty() => self.cmd(Cmd::Rest(REST_OBJECTS[0].into())),
            _ => {}
        }
    }

    // ------------------------------------------------------------------ keys
    pub fn on_key(&mut self, k: KeyEvent) {
        if k.modifiers.contains(KeyModifiers::CONTROL) && k.code == KeyCode::Char('c') {
            self.quit = true;
            return;
        }
        if self.modal.is_some() {
            self.modal_key(k);
            return;
        }
        if self.filtering {
            match k.code {
                KeyCode::Esc => {
                    self.filter.clear();
                    self.filtering = false;
                }
                KeyCode::Enter => self.filtering = false,
                KeyCode::Backspace => {
                    self.filter.pop();
                }
                KeyCode::Char(c) => self.filter.push(c),
                _ => {}
            }
            self.reset_selection();
            return;
        }
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        match k.code {
            KeyCode::Char('q') => {
                self.quit = true;
                return;
            }
            KeyCode::Char('?') => {
                self.modal = Some(Modal::Help);
                return;
            }
            KeyCode::Char('R') => {
                self.modal = Some(Modal::Confirm {
                    text: format!(
                        "Restart the {}?\n\nInternet, Wi-Fi and phones will be down for about 2–4 minutes.",
                        self.product
                    ),
                    action: Action::Reboot,
                });
                return;
            }
            KeyCode::F(5) => {
                self.refresh();
                self.say("refreshing…", Level::Info);
                return;
            }
            KeyCode::Char('r') if ctrl => {
                self.refresh();
                return;
            }
            KeyCode::Tab => {
                self.switch_tab((self.tab + 1) % TABS.len());
                return;
            }
            KeyCode::BackTab => {
                self.switch_tab((self.tab + TABS.len() - 1) % TABS.len());
                return;
            }
            KeyCode::Char(c @ '1'..='8') => {
                self.switch_tab(c as usize - '1' as usize);
                return;
            }
            KeyCode::Char('/') if self.filterable() => {
                self.filtering = true;
                return;
            }
            KeyCode::Esc if !self.filter.is_empty() => {
                self.filter.clear();
                self.reset_selection();
                return;
            }
            _ => {}
        }
        match self.tab {
            T_DEVICES => self.devices_key(k.code),
            T_FORWARDS => self.forwards_key(k.code),
            T_WIFI => self.wifi_key(k.code),
            T_LOG => {
                let n = self.visible_log().len();
                self.log_state.select(nav(self.log_state.selected(), n, k.code));
            }
            T_PAGES => self.pages_key(k.code),
            T_EXPLORER => self.explorer_key(k.code),
            _ => {}
        }
    }

    fn reset_selection(&mut self) {
        self.dev_state.select(Some(0));
        self.log_state.select(Some(0));
        self.page_state.select(Some(0));
    }

    fn devices_key(&mut self, code: KeyCode) {
        if is_nav(code) {
            let n = self.visible_devices().len();
            self.dev_state.select(nav(self.dev_state.selected(), n, code));
            return;
        }
        let Some(d) = self.sel_device() else {
            if code == KeyCode::Char('o') {
                self.show_offline = !self.show_offline;
            }
            return;
        };
        let uid = s(&d, "UID").to_string();
        match code {
            KeyCode::Char('o') => {
                self.show_offline = !self.show_offline;
                self.dev_state.select(Some(0));
            }
            KeyCode::Char('n') => {
                self.modal = Some(Modal::Input {
                    title: "New device name".into(),
                    buf: dev_name(&d).into(),
                    masked: false,
                    action: Action::Rename(uid),
                })
            }
            KeyCode::Char('b') => {
                let block = !on(&d, "blocked");
                self.modal = Some(Modal::Confirm {
                    text: format!(
                        "{} internet access for {}?",
                        if block { "BLOCK" } else { "Unblock" },
                        dev_name(&d)
                    ),
                    action: Action::Block(uid, block),
                });
            }
            KeyCode::Enter => {
                let mut t = String::new();
                for k in [
                    "name", "friendly_name", "ip", "mac", "vendorname", "modelname", "device_class", "flags",
                    "static_dhcp", "speed", "UID",
                ] {
                    if !s(&d, k).is_empty() {
                        t.push_str(&format!("{k:<14} {}\n", s(&d, k)));
                    }
                }
                for il in arr(&d, "iplist") {
                    for e in arr(il, "entry") {
                        t.push_str(&format!("{:<14} {}\n", s(e, "addrtype"), s(e, "ip")));
                    }
                }
                self.modal = Some(Modal::Info { title: dev_name(&d).into(), text: t });
            }
            _ => {}
        }
    }

    fn forwards_key(&mut self, code: KeyCode) {
        let n = arr(&self.snap.forwards, "rule").len();
        if is_nav(code) {
            self.fw_state.select(nav(self.fw_state.selected(), n, code));
            return;
        }
        match code {
            KeyCode::Char('a') => {
                let mut devices: Vec<(String, String)> = self
                    .snap
                    .devices
                    .iter()
                    .filter(|d| !s(d, "ip").is_empty())
                    .map(|d| (format!("{} ({})", dev_name(d), s(d, "ip")), s(d, "UID").to_string()))
                    .collect();
                devices.sort_by_key(|(l, _)| l.to_lowercase());
                self.modal = Some(Modal::Forward(ForwardForm {
                    field: 0,
                    desc: String::new(),
                    devices,
                    dev: 0,
                    proto: 0,
                    port: String::new(),
                    endport: String::new(),
                    fwport: String::new(),
                }));
            }
            KeyCode::Char('x') => {
                let exp = arr(&self.snap.forwards, "exposed_hosts");
                let Some(e) = exp.first().cloned() else {
                    self.say("no exposed host configured – set it up once in the web UI", Level::Warn);
                    return;
                };
                let active = on(&e, "activated");
                let target = format!("{} ({})", s(&e, "fwip"), self.device_label(s(&e, "landeviceref")));
                self.modal = Some(Modal::Confirm {
                    text: if active {
                        format!("DISABLE exposed host {target}?\n\nEverything behind it becomes unreachable from the internet.")
                    } else {
                        format!("ENABLE exposed host {target}?\n\nAll incoming ports will be forwarded to it.")
                    },
                    action: Action::Exposed(e, !active),
                });
            }
            _ => {}
        }
        let Some(r) = self.sel_rule() else { return };
        let uid = s(&r, "UID").to_string();
        match code {
            KeyCode::Char(' ') => {
                let new = !on(&r, "activated");
                self.cmd(Cmd::Put {
                    path: format!("forwardrules/rule/{uid}"),
                    body: json!({"activated": if new {"1"} else {"0"}}),
                    ok: format!("{}: {}", s(&r, "description"), if new { "enabled" } else { "disabled" }),
                });
            }
            KeyCode::Char('d') => {
                self.modal = Some(Modal::Confirm {
                    text: format!("Delete port forward '{}'?", s(&r, "description")),
                    action: Action::DeleteRule(uid, s(&r, "description").into()),
                })
            }
            KeyCode::Char('e') => {
                self.modal = Some(Modal::Input {
                    title: "Description".into(),
                    buf: s(&r, "description").into(),
                    masked: false,
                    action: Action::RuleDesc(uid),
                })
            }
            _ => {}
        }
    }

    fn wifi_key(&mut self, code: KeyCode) {
        let w = &self.snap.wlan;
        let toggle = |field: &'static str, label: &'static str| {
            let new = !on(w, field);
            Modal::Confirm {
                text: format!("Turn {label} {}?", if new { "ON" } else { "OFF" }),
                action: Action::Wifi(field, label, new),
            }
        };
        self.modal = match code {
            KeyCode::Char('t') => Some(toggle("ap_enabled", "2.4 GHz Wi-Fi")),
            KeyCode::Char('f') => Some(toggle("ap_enabled_scnd", "5 GHz Wi-Fi")),
            KeyCode::Char('g') => Some(toggle("guest_ap_enabled", "guest Wi-Fi")),
            KeyCode::Char('s') => Some(Modal::Input {
                title: "Wi-Fi name (SSID)".into(),
                buf: s(w, "ssid").into(),
                masked: false,
                action: Action::Ssid,
            }),
            KeyCode::Char('w') => Some(Modal::Input {
                title: "New Wi-Fi password (8–63 characters)".into(),
                buf: String::new(),
                masked: true,
                action: Action::Psk,
            }),
            KeyCode::Char('p') => {
                self.show_psk = !self.show_psk;
                None
            }
            _ => None,
        };
    }

    fn pages_key(&mut self, code: KeyCode) {
        match code {
            KeyCode::Left | KeyCode::Char('h') => self.page_right = false,
            KeyCode::Right | KeyCode::Char('l') => self.page_right = true,
            KeyCode::Enter if !self.page_right => {
                let v = self.visible_pages();
                if let Some((pid, _, _)) = self.page_state.selected().and_then(|i| v.get(i)) {
                    let pid = pid.clone();
                    self.cmd(Cmd::Page(pid));
                    self.page_right = true;
                }
            }
            c if is_nav(c) => {
                if self.page_right {
                    let n = self.page_rows.len();
                    self.page_row_state.select(nav(self.page_row_state.selected(), n, c));
                } else {
                    let n = self.visible_pages().len();
                    self.page_state.select(nav(self.page_state.selected(), n, c));
                }
            }
            _ => {}
        }
    }

    fn explorer_key(&mut self, code: KeyCode) {
        match code {
            KeyCode::Left | KeyCode::Char('h') => self.rest_right = false,
            KeyCode::Right | KeyCode::Char('l') => self.rest_right = true,
            KeyCode::Char('o') => {
                self.modal = Some(Modal::Input {
                    title: "Open REST object (e.g. box, wlan, landevice)".into(),
                    buf: String::new(),
                    masked: false,
                    action: Action::OpenObject,
                })
            }
            KeyCode::Enter if !self.rest_right => {
                if let Some(o) = self.rest_state.selected().and_then(|i| REST_OBJECTS.get(i)) {
                    self.rest_row_state.select(Some(0));
                    self.cmd(Cmd::Rest(o.to_string()));
                    self.rest_right = true;
                }
            }
            KeyCode::Enter => {
                let Some(row) = self.rest_row_state.selected().and_then(|i| self.rest_rows.get(i)) else { return };
                let Some(val) = row.value.clone() else { return };
                match json::rest_target(&self.rest_obj, &self.rest_root, &row.path) {
                    Some((path, key)) => {
                        self.modal = Some(Modal::Input {
                            title: format!("PUT {path}  →  {key}"),
                            buf: val,
                            masked: false,
                            action: Action::RestEdit { path, key },
                        })
                    }
                    None => self.say("this value is nested too deep to be written directly", Level::Warn),
                }
            }
            c if is_nav(c) => {
                if self.rest_right {
                    let n = self.rest_rows.len();
                    self.rest_row_state.select(nav(self.rest_row_state.selected(), n, c));
                } else {
                    self.rest_state.select(nav(self.rest_state.selected(), REST_OBJECTS.len(), c));
                }
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------------ modals
    fn modal_key(&mut self, k: KeyEvent) {
        let Some(modal) = self.modal.take() else { return };
        match modal {
            Modal::Help | Modal::Info { .. } => {
                if !matches!(k.code, KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q' | '?')) {
                    self.modal = Some(modal);
                }
            }
            Modal::Reboot { done, .. } => {
                // can't dismiss while the restart is in progress
                if done.is_none() || !matches!(k.code, KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q')) {
                    self.modal = Some(modal);
                }
            }
            Modal::Confirm { text, action } => match k.code {
                KeyCode::Char('y' | 'Y') => self.perform(action, None),
                KeyCode::Char('n' | 'N') | KeyCode::Esc => {}
                _ => self.modal = Some(Modal::Confirm { text, action }),
            },
            Modal::Input { title, mut buf, masked, action } => match k.code {
                KeyCode::Esc => {}
                KeyCode::Enter => self.perform(action, Some(buf)),
                KeyCode::Backspace => {
                    buf.pop();
                    self.modal = Some(Modal::Input { title, buf, masked, action });
                }
                KeyCode::Char(c) => {
                    buf.push(c);
                    self.modal = Some(Modal::Input { title, buf, masked, action });
                }
                _ => self.modal = Some(Modal::Input { title, buf, masked, action }),
            },
            Modal::Forward(mut f) => {
                const FIELDS: usize = 6;
                match k.code {
                    KeyCode::Esc => return,
                    KeyCode::Tab | KeyCode::Down => f.field = (f.field + 1) % FIELDS,
                    KeyCode::BackTab | KeyCode::Up => f.field = (f.field + FIELDS - 1) % FIELDS,
                    KeyCode::Left | KeyCode::Right if f.field == 1 && !f.devices.is_empty() => {
                        let n = f.devices.len();
                        f.dev = if k.code == KeyCode::Left { (f.dev + n - 1) % n } else { (f.dev + 1) % n };
                    }
                    KeyCode::Left | KeyCode::Right | KeyCode::Char(' ') if f.field == 2 => {
                        f.proto = (f.proto + 1) % PROTOCOLS.len();
                    }
                    KeyCode::Backspace => {
                        match f.field {
                            0 => f.desc.pop(),
                            3 => f.port.pop(),
                            4 => f.endport.pop(),
                            5 => f.fwport.pop(),
                            _ => None,
                        };
                    }
                    KeyCode::Char(c) => match f.field {
                        0 => f.desc.push(c),
                        3 if c.is_ascii_digit() => f.port.push(c),
                        4 if c.is_ascii_digit() => f.endport.push(c),
                        5 if c.is_ascii_digit() => f.fwport.push(c),
                        _ => {}
                    },
                    KeyCode::Enter => {
                        if let Some(body) = self.forward_body(&f) {
                            self.pending_add = body.get("description").and_then(Value::as_str).map(String::from);
                            self.cmd(Cmd::Post {
                                path: "forwardrules/rule".into(),
                                body,
                                ok: "port forward created".into(),
                            });
                            return;
                        }
                    }
                    _ => {}
                }
                self.modal = Some(Modal::Forward(f));
            }
        }
    }

    fn forward_body(&mut self, f: &ForwardForm) -> Option<Value> {
        let proto = PROTOCOLS[f.proto];
        let needs_port = matches!(proto, "TCP" | "UDP");
        let Some((_, uid)) = f.devices.get(f.dev) else {
            self.say("no device to forward to", Level::Err);
            return None;
        };
        if needs_port && f.port.is_empty() {
            self.say("external port is required", Level::Err);
            return None;
        }
        let p: u32 = f.port.parse().unwrap_or(0);
        let ep: u32 = f.endport.parse().unwrap_or(p);
        let fp: u32 = f.fwport.parse().unwrap_or(p);
        if needs_port && (p == 0 || p > 65535 || ep < p || ep > 65535 || fp == 0 || fp + (ep - p) > 65535) {
            self.say("invalid port range", Level::Err);
            return None;
        }
        let (ps, eps, fps, feps) = if needs_port {
            (p.to_string(), ep.to_string(), fp.to_string(), (fp + ep - p).to_string())
        } else {
            Default::default()
        };
        let desc = if f.desc.is_empty() { format!("{proto} {ps}").trim().to_string() } else { f.desc.clone() };
        Some(json!({
            "description": desc, "protocol": proto,
            "port": ps, "endport": eps, "fwport": fps, "fwendport": feps,
            "landeviceref": uid, "activated": "1",
        }))
    }

    fn perform(&mut self, action: Action, input: Option<String>) {
        let input = input.unwrap_or_default();
        match action {
            Action::Rename(uid) if !input.trim().is_empty() => self.cmd(Cmd::Put {
                path: format!("landevice/landevice/{uid}"),
                body: json!({"friendly_name": input.trim()}),
                ok: format!("renamed to {}", input.trim()),
            }),
            Action::Block(uid, block) => self.cmd(Cmd::Put {
                path: format!("landevice/landevice/{uid}"),
                body: json!({"blocked": if block {"1"} else {"0"}}),
                ok: if block { "device blocked".into() } else { "device unblocked".into() },
            }),
            Action::DeleteRule(uid, desc) => self.cmd(Cmd::Delete {
                path: format!("forwardrules/rule/{uid}"),
                ok: format!("deleted '{desc}'"),
            }),
            Action::RuleDesc(uid) if !input.is_empty() => self.cmd(Cmd::Put {
                path: format!("forwardrules/rule/{uid}"),
                body: json!({"description": input}),
                ok: "description changed".into(),
            }),
            Action::Exposed(mut e, enable) => {
                e["activated"] = json!(if enable { "1" } else { "0" });
                self.cmd(Cmd::Put {
                    path: "forwardrules".into(),
                    body: json!({"exposed_hosts": [e]}),
                    ok: format!("exposed host {}", if enable { "enabled" } else { "disabled" }),
                })
            }
            Action::Wifi(field, label, new) => {
                let mut body = json!({ field: if new {"1"} else {"0"} });
                if new && field != "guest_ap_enabled" {
                    body["wlan_enable"] = json!("1");
                }
                self.cmd(Cmd::Put {
                    path: "wlan".into(),
                    body,
                    ok: format!("{label} {}", if new { "on" } else { "off" }),
                })
            }
            Action::Ssid if !input.trim().is_empty() => self.cmd(Cmd::Put {
                path: "wlan".into(),
                body: json!({"ssid": input.trim()}),
                ok: "SSID changed".into(),
            }),
            Action::Psk => {
                if (8..=63).contains(&input.chars().count()) {
                    self.cmd(Cmd::Put { path: "wlan".into(), body: json!({"pskvalue": input}), ok: "Wi-Fi password changed".into() })
                } else {
                    self.say("Wi-Fi password must be 8–63 characters", Level::Err)
                }
            }
            Action::RestEdit { path, key } => {
                self.modal = Some(Modal::Confirm {
                    text: format!("Write to the box?\n\nPUT {path}\n{key} = {input:?}"),
                    action: Action::RestPut { path, key, value: input },
                })
            }
            Action::RestPut { path, key, value } => {
                self.cmd(Cmd::Put { path, body: json!({ key.clone(): value }), ok: format!("{key} written") })
            }
            Action::OpenObject if !input.trim().is_empty() => {
                self.rest_row_state.select(Some(0));
                self.rest_right = true;
                self.cmd(Cmd::Rest(input.trim().to_string()))
            }
            Action::Reboot => {
                self.modal = Some(Modal::Reboot {
                    status: "sending restart request…".into(),
                    done: None,
                    started: Instant::now(),
                });
                self.cmd(Cmd::Reboot);
            }
            _ => {}
        }
    }
}
