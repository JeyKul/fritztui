//! Rendering.

use crate::api::{arr, on, s};
use crate::app::*;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{
    Block, BorderType, Borders, Cell, Clear, List, ListItem, Paragraph, Row, Sparkline, Table, Tabs, Wrap,
};
use ratatui::Frame;
use serde_json::Value;
use std::time::{SystemTime, UNIX_EPOCH};

const ACCENT: Color = Color::Cyan;

fn sel_style() -> Style {
    Style::new().bg(Color::DarkGray).add_modifier(Modifier::BOLD)
}

fn block(title: &str) -> Block<'_> {
    Block::new()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(Color::DarkGray))
        .title(Span::styled(format!(" {title} "), Style::new().fg(ACCENT).bold()))
}

fn onoff(b: bool) -> Span<'static> {
    if b {
        "on".green().bold()
    } else {
        "off".red()
    }
}

fn kv(k: &str, v: impl Into<String>) -> Line<'static> {
    Line::from(vec![format!("{k:<16}").dark_gray(), Span::raw(v.into())])
}

fn kvs(k: &str, v: Vec<Span<'static>>) -> Line<'static> {
    let mut spans = vec![format!("{k:<16}").dark_gray()];
    spans.extend(v);
    Line::from(spans)
}

fn mbit(kbit: f64) -> String {
    if kbit >= 1_000_000.0 {
        format!("{:.2} Gbit/s", kbit / 1_000_000.0)
    } else {
        format!("{:.1} Mbit/s", kbit / 1000.0)
    }
}

fn ago(epoch: i64) -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let d = (now - epoch).max(0);
    let (dd, h, m) = (d / 86400, d % 86400 / 3600, d % 3600 / 60);
    if dd > 0 {
        format!("{dd}d {h}h {m}m")
    } else {
        format!("{h}h {m}m")
    }
}

fn centered(area: Rect, w: u16, h: u16) -> Rect {
    let w = w.min(area.width.saturating_sub(2));
    let h = h.min(area.height.saturating_sub(2));
    Rect::new(area.x + (area.width - w) / 2, area.y + (area.height - h) / 2, w, h)
}

pub fn draw(f: &mut Frame, app: &mut App) {
    let [top, tabs_area, body, status, hints] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(5),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .areas(f.area());

    // title bar
    let spinner = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
    let tick = (SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() / 100) as usize;
    let busy = if app.busy > 0 { spinner[tick % spinner.len()] } else { " " };
    let left = Line::from(vec![
        " fritztui ".black().on_cyan().bold(),
        format!(" {} @ {} ({}) ", app.product, app.host, app.user).into(),
        busy.cyan(),
    ]);
    let right = Line::from(vec![" R ".black().on_red().bold(), " Restart box  ".red(), " ? ".black().on_gray(), " help ".into()]);
    f.render_widget(Paragraph::new(left), top);
    f.render_widget(Paragraph::new(right).alignment(Alignment::Right), top);

    let titles: Vec<Line> = TABS.iter().enumerate().map(|(i, t)| Line::from(format!("{} {t}", i + 1))).collect();
    f.render_widget(
        Tabs::new(titles)
            .select(app.tab)
            .highlight_style(Style::new().fg(Color::Black).bg(ACCENT).bold())
            .divider("│"),
        tabs_area,
    );

    if !app.loaded {
        f.render_widget(Paragraph::new("loading…").alignment(Alignment::Center).block(block("")), body);
    } else {
        match app.tab {
            T_OVERVIEW => overview(f, app, body),
            T_DEVICES => devices(f, app, body),
            T_FORWARDS => forwards(f, app, body),
            T_WIFI => wifi(f, app, body),
            T_LOG => log(f, app, body),
            T_SYSTEM => system(f, app, body),
            T_PAGES => pages(f, app, body),
            T_EXPLORER => explorer(f, app, body),
            _ => {}
        }
    }

    // status line
    let (msg, lvl, at) = &app.status;
    let line = if app.filtering || !app.filter.is_empty() {
        Line::from(vec![" filter: ".black().on_yellow(), format!(" {}", app.filter).into(), if app.filtering { "▏".yellow() } else { "".into() }])
    } else if at.elapsed().as_secs() < 12 {
        let st = match lvl {
            Level::Info => Style::new().fg(Color::Gray),
            Level::Ok => Style::new().fg(Color::Green),
            Level::Warn => Style::new().fg(Color::Yellow),
            Level::Err => Style::new().fg(Color::Red).bold(),
        };
        Line::from(Span::styled(format!(" {msg}"), st))
    } else {
        Line::default()
    };
    f.render_widget(Paragraph::new(line), status);

    let h = match app.tab {
        T_DEVICES => "↑↓ select  enter details  n rename  b block/unblock  o hide offline  / filter",
        T_FORWARDS => "↑↓ select  space on/off  a add  e edit description  d delete  x exposed host",
        T_WIFI => "t 2.4 GHz on/off  f 5 GHz on/off  g guest on/off  s SSID  w password  p show password",
        T_LOG => "↑↓ scroll  / filter",
        T_SYSTEM => "R restart the FRITZ!Box",
        T_PAGES => "↑↓ select  enter load  ←→ switch pane  / filter",
        T_EXPLORER => "↑↓ select  enter load / edit value  ←→ switch pane  o open object",
        _ => "",
    };
    f.render_widget(
        Paragraph::new(Line::from(vec![format!(" {h}").dark_gray(), "   tab/1-8 switch  F5 refresh  q quit".dark_gray()])),
        hints,
    );

    if let Some(m) = &app.modal {
        modal(f, app, m);
    }
}

// ---------------------------------------------------------------------- tabs
fn overview(f: &mut Frame, app: &App, area: Rect) {
    let o = &app.snap.overview;
    let [l, r] = Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)]).areas(area);
    let [l1, l2] = Layout::vertical([Constraint::Length(11), Constraint::Min(0)]).areas(l);
    let [r1, r2] = Layout::vertical([Constraint::Length(9), Constraint::Min(0)]).areas(r);

    // internet
    let mut lines = vec![];
    if let Some(c) = o.pointer("/internet/connections/0") {
        let connected = s(c, "state") == "connected";
        lines.push(kvs("Status", vec![if connected { "connected".green().bold() } else { s(c, "state").to_string().red().bold() }]));
        lines.push(kv("Provider", format!("{} ({})", s(c, "provider"), s(c, "medium"))));
        let down = c.get("downstream").and_then(Value::as_f64).unwrap_or(0.0);
        let up = c.get("upstream").and_then(Value::as_f64).unwrap_or(0.0);
        lines.push(kv("Speed", format!("↓ {}   ↑ {}", mbit(down), mbit(up))));
        if let Some(v4) = c.get("ipv4") {
            lines.push(kv("IPv4", s(v4, "ip")));
            if let Some(since) = v4.get("since").and_then(Value::as_i64) {
                lines.push(kv("Connected for", ago(since)));
            }
            if v4.get("dslite").and_then(Value::as_bool) == Some(true) {
                lines.push(kv("", "DS-Lite (no own public IPv4)"));
            }
        }
        if let Some(v6) = c.get("ipv6") {
            lines.push(kv("IPv6", s(v6, "ip")));
            lines.push(kv("IPv6 prefix", s(v6, "prefix")));
        }
    } else {
        lines.push(Line::from("no internet data".dark_gray()));
    }
    f.render_widget(Paragraph::new(lines).block(block("Internet")), l1);

    // box
    let fo = o.get("fritzos").cloned().unwrap_or(Value::Null);
    let upd = fo.get("isUpdateAvail").and_then(Value::as_bool).unwrap_or(false);
    let lines = vec![
        kv("Model", s(&fo, "Productname")),
        kv("FRITZ!OS", s(&fo, "nspver")),
        kvs("Update", vec![if upd { "available!".yellow().bold() } else { "up to date".green() }]),
        kv("Box time", s(&fo, "boxDate")),
        kv("Energy usage", format!("{} %", s(&fo, "energy"))),
        kvs("UPnP", vec![onoff(on(&app.snap.box_, "upnp_activated"))]),
        kvs("Night mode", vec![onoff(on(&app.snap.box_, "night_time_control_enabled"))]),
    ];
    f.render_widget(Paragraph::new(lines).block(block("FRITZ!Box")), l2);

    // network
    let online = app.snap.devices.iter().filter(|d| on(d, "active")).count();
    let lan = o.pointer("/lan/txt").and_then(Value::as_str).unwrap_or("");
    let w = &app.snap.wlan;
    let lines = vec![
        kv("Devices", format!("{online} online / {} known", app.snap.devices.len())),
        kv("LAN", lan),
        kvs("Wi-Fi 2.4 GHz", vec![onoff(on(w, "ap_enabled")), format!("  {}", s(w, "ssid")).into()]),
        kvs("Wi-Fi 5 GHz", vec![onoff(on(w, "ap_enabled_scnd")), format!("  {}", s(w, "ssid_scnd")).into()]),
        kvs("Guest Wi-Fi", vec![onoff(on(w, "guest_ap_enabled")), format!("  {}", s(w, "guest_ssid")).into()]),
        kv("DHCP lease", format!("{} h", s(&app.snap.box_, "dhcpserver_lease_time").parse::<u64>().unwrap_or(0) / 3600)),
    ];
    f.render_widget(Paragraph::new(lines).block(block("Home network")), r1);

    // forwards
    let fw = &app.snap.forwards;
    let rules = arr(fw, "rule");
    let mut lines = vec![kv(
        "Port forwards",
        format!("{} active of {}", rules.iter().filter(|r| on(r, "activated")).count(), rules.len()),
    )];
    for e in arr(fw, "exposed_hosts") {
        lines.push(kvs(
            "Exposed host",
            vec![onoff(on(e, "activated")), format!("  {} ({})", s(e, "fwip"), app.device_label(s(e, "landeviceref"))).into()],
        ));
    }
    for r in rules.iter().take(8) {
        lines.push(Line::from(vec![
            if on(r, "activated") { "  ● ".green() } else { "  ○ ".dark_gray() },
            format!("{:<5} {:<12} → {}  {}", s(r, "protocol"), s(r, "port"), app.device_label(s(r, "landeviceref")), s(r, "description")).into(),
        ]));
    }
    f.render_widget(Paragraph::new(lines).block(block("Sharing")), r2);
}

fn devices(f: &mut Frame, app: &mut App, area: Rect) {
    let rows: Vec<Row> = app
        .visible_devices()
        .iter()
        .map(|d| {
            let flags = s(d, "flags");
            let conn = if flags.contains("ethernet") {
                "LAN"
            } else if !s(d, "wlan_UIDs").is_empty() {
                "Wi-Fi"
            } else {
                ""
            };
            let style = if on(d, "active") { Style::new() } else { Style::new().fg(Color::DarkGray) };
            Row::new(vec![
                Cell::from(if on(d, "active") { "●".green() } else { "○".dark_gray() }),
                Cell::from(dev_name(d).to_string()),
                Cell::from(s(d, "ip").to_string()),
                Cell::from(s(d, "mac").to_string()),
                Cell::from(s(d, "device_class").to_string()),
                Cell::from(conn),
                Cell::from(if on(d, "blocked") { "blocked".red().bold() } else { "".into() }),
            ])
            .style(style)
        })
        .collect();
    let n = rows.len();
    let title = format!("Devices ({n}{})", if app.show_offline { "" } else { " online" });
    let t = Table::new(
        rows,
        [
            Constraint::Length(2),
            Constraint::Min(20),
            Constraint::Length(16),
            Constraint::Length(18),
            Constraint::Length(12),
            Constraint::Length(6),
            Constraint::Length(8),
        ],
    )
    .header(Row::new(["", "Name", "IP", "MAC", "Type", "Conn", "Internet"]).style(Style::new().fg(ACCENT).bold()))
    .block(block(&title))
    .row_highlight_style(sel_style());
    f.render_stateful_widget(t, area, &mut app.dev_state);
}

fn forwards(f: &mut Frame, app: &mut App, area: Rect) {
    let fw = app.snap.forwards.clone();
    let [main, foot] = Layout::vertical([Constraint::Min(3), Constraint::Length(3)]).areas(area);
    let range = |a: &str, b: &str| if b.is_empty() || a == b { a.to_string() } else { format!("{a}-{b}") };
    let rows: Vec<Row> = arr(&fw, "rule")
        .iter()
        .map(|r| {
            Row::new(vec![
                Cell::from(onoff(on(r, "activated"))),
                Cell::from(s(r, "description").to_string()),
                Cell::from(s(r, "protocol").to_string()),
                Cell::from(range(s(r, "port"), s(r, "endport"))),
                Cell::from(app.device_label(s(r, "landeviceref"))),
                Cell::from(range(s(r, "fwport"), s(r, "fwendport"))),
            ])
        })
        .collect();
    let t = Table::new(
        rows,
        [
            Constraint::Length(4),
            Constraint::Min(20),
            Constraint::Length(6),
            Constraint::Length(13),
            Constraint::Min(16),
            Constraint::Length(13),
        ],
    )
    .header(Row::new(["On", "Description", "Proto", "External", "→ Device", "Internal"]).style(Style::new().fg(ACCENT).bold()))
    .block(block("Port forwards"))
    .row_highlight_style(sel_style());
    f.render_stateful_widget(t, main, &mut app.fw_state);

    let exp: Vec<Span> = match arr(&fw, "exposed_hosts").first() {
        Some(e) => vec![
            "Exposed host: ".dark_gray(),
            onoff(on(e, "activated")),
            format!("  {} ({})   – press x to toggle", s(e, "fwip"), app.device_label(s(e, "landeviceref"))).into(),
        ],
        None => vec!["No exposed host configured.".dark_gray()],
    };
    f.render_widget(Paragraph::new(Line::from(exp)).block(block("Exposed host")), foot);
}

fn wifi(f: &mut Frame, app: &App, area: Rect) {
    let w = &app.snap.wlan;
    let psk = s(w, "pskvalue");
    let shown = if app.show_psk { psk.to_string() } else { "•".repeat(psk.chars().count()) };
    let clients: Vec<&Value> = arr(w, "wlanlist").iter().filter(|c| s(c, "state") != "0" && !s(c, "state").is_empty()).collect();
    let enc = match s(w, "guest_encryption") {
        "0" => "none",
        "2" => "WPA2",
        "3" => "WPA2 + WPA3",
        "4" => "WPA3",
        x => x,
    };
    let mut lines = vec![
        kvs("2.4 GHz", vec![onoff(on(w, "ap_enabled")), format!("   SSID {}   channel {}", s(w, "ssid"), s(w, "channel")).into()]),
        kvs("5 GHz", vec![onoff(on(w, "ap_enabled_scnd")), format!("   SSID {}   channel {}", s(w, "ssid_scnd"), s(w, "channel_scnd")).into()]),
        kv("Password", shown),
        Line::default(),
        kvs("Guest Wi-Fi", vec![onoff(on(w, "guest_ap_enabled")), format!("   SSID {}   ({enc})", s(w, "guest_ssid")).into()]),
        kvs("MAC filter", vec![onoff(on(w, "is_macfilter_active"))]),
        kvs("Auto channel", vec![onoff(on(w, "auto_settings"))]),
        Line::default(),
        kv("Clients", format!("{} connected", clients.len())),
    ];
    for c in clients {
        let name = app
            .snap
            .devices
            .iter()
            .find(|d| s(d, "mac").eq_ignore_ascii_case(s(c, "mac")))
            .map(|d| dev_name(d).to_string())
            .unwrap_or_else(|| s(c, "mac").to_string());
        lines.push(Line::from(format!("  {name:<28} {} dBm  {} Mbit/s", s(c, "rssi"), s(c, "speed"))));
    }
    f.render_widget(Paragraph::new(lines).block(block("Wi-Fi")).wrap(Wrap { trim: false }), area);
}

fn log(f: &mut Frame, app: &mut App, area: Rect) {
    let items: Vec<ListItem> = app
        .visible_log()
        .iter()
        .map(|e| {
            let g = s(e, "group");
            let gc = match g {
                "sys" => Color::Blue,
                "net" => Color::Green,
                "wlan" => Color::Magenta,
                "fon" => Color::Yellow,
                "usb" => Color::Cyan,
                _ => Color::Gray,
            };
            ListItem::new(Line::from(vec![
                format!("{} {} ", s(e, "date"), s(e, "time")).dark_gray(),
                Span::styled(format!("{g:<5}"), Style::new().fg(gc)),
                format!(" {}", s(e, "msg")).into(),
            ]))
        })
        .collect();
    let title = format!("Event log ({})", items.len());
    f.render_stateful_widget(List::new(items).block(block(&title)).highlight_style(sel_style()), area, &mut app.log_state);
}

fn series(v: &Value, idx: usize) -> Vec<f64> {
    v.pointer(&format!("/series/{idx}"))
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_f64().or_else(|| x.as_str().and_then(|s| s.parse().ok())))
                .collect()
        })
        .unwrap_or_default()
}

fn system(f: &mut Frame, app: &App, area: Rect) {
    let [l, r] = Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)]).areas(area);
    let fo = app.snap.overview.get("fritzos").cloned().unwrap_or(Value::Null);
    let mut lines = vec![
        kv("Model", s(&fo, "Productname")),
        kv("FRITZ!OS", s(&fo, "nspver")),
        kv("Box time", s(&fo, "boxDate")),
    ];
    if let Some(sys) = &app.sys {
        if let Some(line) = sys.cable.pointer("/connectionData/line/0") {
            lines.push(kv("Cable mode", s(line, "mode")));
            lines.push(kv("Cable uptime", s(line, "time")));
        }
        let led = sys.led.get("ledSettings").cloned().unwrap_or(Value::Null);
        lines.push(kvs("LEDs", vec![if s(&led, "ledDisplay") == "0" { "on".green() } else { "off".red() }]));
        if let Some(d) = sys.energy.get("drain").and_then(Value::as_array) {
            lines.push(Line::default());
            lines.push(Line::from("Energy usage".dark_gray()));
            for e in d.iter().take(8) {
                let name = s(e, "name");
                let pct = e.get("actPerc").map(|v| v.to_string().trim_matches('"').to_string()).unwrap_or_default();
                if !name.is_empty() && !pct.is_empty() {
                    lines.push(Line::from(format!("  {name:<34} {pct:>3} %")));
                }
            }
        }
    }
    lines.push(Line::default());
    lines.push(Line::from(vec!["  Press ".into(), " R ".black().on_red().bold(), " to restart the FRITZ!Box.".into()]));
    f.render_widget(Paragraph::new(lines).block(block("System")), l);

    let Some(sys) = &app.sys else {
        f.render_widget(Paragraph::new("loading…").block(block("Load")), r);
        return;
    };
    let [a, b, c] = Layout::vertical([Constraint::Ratio(1, 3); 3]).areas(r);
    let spark = |f: &mut Frame, area: Rect, title: String, data: Vec<f64>, color: Color| {
        let d: Vec<u64> = data.iter().map(|x| *x as u64).collect();
        f.render_widget(Sparkline::default().block(block(&title)).data(&d).style(Style::new().fg(color)).max(100), area);
    };
    let temp = series(&sys.eco.get("cputemp").cloned().unwrap_or_default(), 0);
    let cpu = series(&sys.eco.get("cpuutil").cloned().unwrap_or_default(), 0);
    let ram = sys.eco.get("ramusage").cloned().unwrap_or_default();
    let (fixed, dynamic) = (series(&ram, 0), series(&ram, 1));
    let used: Vec<f64> = fixed.iter().zip(dynamic.iter()).map(|(a, b)| a + b).collect();
    let last = |v: &[f64]| v.last().copied().unwrap_or(0.0);
    spark(f, a, format!("CPU temperature {:.0} °C", last(&temp)), temp.clone(), Color::Red);
    spark(f, b, format!("CPU load {:.0} %", last(&cpu)), cpu.clone(), Color::Yellow);
    spark(f, c, format!("RAM used {:.0} %", last(&used)), used.clone(), Color::Blue);
}

fn json_rows(rows: &[crate::json::Row]) -> Vec<ListItem<'static>> {
    rows.iter()
        .map(|r| {
            let ind = "  ".repeat(r.depth);
            match &r.value {
                Some(v) => ListItem::new(Line::from(vec![
                    format!("{ind}{}", r.label).into(),
                    if r.label.is_empty() { "".into() } else { " = ".dark_gray() },
                    Span::styled(v.clone(), Style::new().fg(Color::LightGreen)),
                ])),
                None => ListItem::new(Line::from(Span::styled(format!("{ind}{}", r.label), Style::new().fg(ACCENT)))),
            }
        })
        .collect()
}

fn pane_block(title: &str, focused: bool) -> Block<'_> {
    let b = block(title);
    if focused {
        b.border_style(Style::new().fg(ACCENT))
    } else {
        b
    }
}

fn pages(f: &mut Frame, app: &mut App, area: Rect) {
    let [l, r] = Layout::horizontal([Constraint::Length(44), Constraint::Min(20)]).areas(area);
    let items: Vec<ListItem> = app
        .visible_pages()
        .iter()
        .map(|(pid, lua, route)| {
            let name = if route.is_empty() { lua.trim_end_matches(".lua").to_string() } else { route.trim_start_matches('/').to_string() };
            ListItem::new(Line::from(vec![format!("{name:<28}").into(), format!(" {pid}").dark_gray()]))
        })
        .collect();
    let title = format!("Web UI pages ({})", items.len());
    f.render_stateful_widget(
        List::new(items).block(pane_block(&title, !app.page_right)).highlight_style(sel_style()),
        l,
        &mut app.page_state,
    );
    if app.page_pid.is_empty() {
        f.render_widget(
            Paragraph::new("Every page of the FRITZ!Box web interface.\n\nSelect one and press enter to see all of its data.\n\nPages that only render HTML (no data behind them) show nothing.\nWizards, restart/reset and firmware pages are hidden on purpose.")
                .wrap(Wrap { trim: false })
                .block(pane_block("Data", app.page_right)),
            r,
        );
    } else if app.page_rows.is_empty() {
        f.render_widget(
            Paragraph::new("This page has no JSON data – it is rendered as HTML by the box.").block(pane_block(&app.page_pid, app.page_right)),
            r,
        );
    } else {
        let title = app.page_pid.clone();
        f.render_stateful_widget(
            List::new(json_rows(&app.page_rows)).block(pane_block(&title, app.page_right)).highlight_style(sel_style()),
            r,
            &mut app.page_row_state,
        );
    }
}

fn explorer(f: &mut Frame, app: &mut App, area: Rect) {
    let [l, r] = Layout::horizontal([Constraint::Length(18), Constraint::Min(20)]).areas(area);
    let items: Vec<ListItem> = REST_OBJECTS.iter().map(|o| ListItem::new(o.to_string())).collect();
    f.render_stateful_widget(
        List::new(items).block(pane_block("REST objects", !app.rest_right)).highlight_style(sel_style()),
        l,
        &mut app.rest_state,
    );
    let title = format!("/api/v0/generic/{}", app.rest_obj);
    f.render_stateful_widget(
        List::new(json_rows(&app.rest_rows)).block(pane_block(&title, app.rest_right)).highlight_style(sel_style()),
        r,
        &mut app.rest_row_state,
    );
}

// ---------------------------------------------------------------------- modals
fn modal(f: &mut Frame, app: &App, m: &Modal) {
    let area = f.area();
    match m {
        Modal::Confirm { text, .. } => {
            let h = text.lines().count() as u16 + 5;
            let r = centered(area, 64, h);
            f.render_widget(Clear, r);
            let mut t = Text::from(text.clone());
            t.push_line(Line::default());
            t.push_line(Line::from(vec![" y ".black().on_green().bold(), " yes    ".into(), " n ".black().on_gray(), " no".into()]));
            f.render_widget(Paragraph::new(t).wrap(Wrap { trim: false }).block(block("Confirm").border_style(Style::new().fg(Color::Yellow))), r);
        }
        Modal::Input { title, buf, masked, .. } => {
            let r = centered(area, 70, 5);
            f.render_widget(Clear, r);
            let shown = if *masked { "•".repeat(buf.chars().count()) } else { buf.clone() };
            let t = Text::from(vec![
                Line::from(vec![shown.into(), "▏".cyan()]),
                Line::from("enter save · esc cancel".dark_gray()),
            ]);
            f.render_widget(Paragraph::new(t).block(block(title).border_style(Style::new().fg(ACCENT))), r);
        }
        Modal::Info { title, text } => {
            let r = centered(area, 80, text.lines().count() as u16 + 4);
            f.render_widget(Clear, r);
            f.render_widget(Paragraph::new(format!("{text}\n(esc to close)")).block(block(title)), r);
        }
        Modal::Forward(form) => {
            let r = centered(area, 76, 13);
            f.render_widget(Clear, r);
            let dev = form.devices.get(form.dev).map(|d| d.0.as_str()).unwrap_or("(no devices)");
            let fields: [(&str, String); 6] = [
                ("Description", form.desc.clone()),
                ("Device  ◂ ▸", dev.to_string()),
                ("Protocol ◂ ▸", PROTOCOLS[form.proto].to_string()),
                ("External port", form.port.clone()),
                ("External end", if form.endport.is_empty() { "(same)".into() } else { form.endport.clone() }),
                ("Internal port", if form.fwport.is_empty() { "(same)".into() } else { form.fwport.clone() }),
            ];
            let mut lines: Vec<Line> = fields
                .iter()
                .enumerate()
                .map(|(i, (k, v))| {
                    let active = i == form.field;
                    Line::from(vec![
                        if active { "▶ ".cyan() } else { "  ".into() },
                        format!("{k:<15}").dark_gray(),
                        if active { Span::styled(v.clone(), Style::new().fg(Color::White).bold()) } else { v.clone().into() },
                        if active && ![1, 2].contains(&i) { "▏".cyan() } else { "".into() },
                    ])
                })
                .collect();
            lines.push(Line::default());
            lines.push(Line::from("tab/↑↓ field · ←→ choose · enter create · esc cancel".dark_gray()));
            lines.push(Line::from("experimental: if the box silently drops the rule you'll get a warning".dark_gray()));
            f.render_widget(Paragraph::new(lines).block(block("New port forward").border_style(Style::new().fg(ACCENT))), r);
        }
        Modal::Help => {
            let text = "\
GLOBAL
  1-8 / tab        switch tab
  R                restart the FRITZ!Box
  F5 / ctrl-r      refresh now (auto-refresh every 20 s)
  /                filter list (devices, log, pages)
  ?                this help        q  quit

DEVICES      enter details · n rename · b block internet · o hide offline
PORTS        space on/off · a add · e description · d delete · x exposed host
WI-FI        t 2.4 GHz · f 5 GHz · g guest · s SSID · w password · p show
ALL PAGES    every page of the web UI, shown as data (read-only)
EXPLORER     REST API objects – enter on a value edits it on the box

Every change asks first. Config: ~/.config/fritztui/config.json";
            let r = centered(area, 82, 20);
            f.render_widget(Clear, r);
            f.render_widget(Paragraph::new(text).block(block("Help")), r);
        }
        Modal::Reboot { status, done, started } => {
            let r = centered(area, 64, 8);
            f.render_widget(Clear, r);
            let secs = started.elapsed().as_secs();
            let head = match done {
                None => Line::from(vec![format!("Restarting {}…  ", app.product).yellow().bold(), format!("{}:{:02}", secs / 60, secs % 60).dark_gray()]),
                Some(true) => Line::from("Restart complete.".green().bold()),
                Some(false) => Line::from("Restart failed.".red().bold()),
            };
            let foot = if done.is_some() { "esc / enter to close".dark_gray() } else { "please wait – the box is unreachable meanwhile".dark_gray() };
            let t = Text::from(vec![head, Line::default(), Line::from(status.clone()), Line::default(), Line::from(foot)]);
            f.render_widget(Paragraph::new(t).wrap(Wrap { trim: false }).block(block("Restart").border_style(Style::new().fg(Color::Red))), r);
        }
    }
}
