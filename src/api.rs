//! Minimal client for the FRITZ!Box web interface.
//!
//! Three channels are used, all with the same session id (SID):
//!   * `/login_sid.lua?version=2`  – PBKDF2 (or legacy MD5) challenge login
//!   * `/api/v0/generic/<obj>`     – JSON REST API of FRITZ!OS 8 (read + write)
//!   * `/data.lua`                 – the classic UI's per-page JSON data

use serde_json::Value;
use std::fmt;
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct ApiError(pub String);

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for ApiError {}

pub type Result<T> = std::result::Result<T, ApiError>;

fn err<T>(msg: impl Into<String>) -> Result<T> {
    Err(ApiError(msg.into()))
}

pub struct Client {
    pub host: String,
    pub user: String,
    password: String,
    pub sid: String,
    agent: ureq::Agent,
    quick: ureq::Agent,
}

/// Body + status of an HTTP exchange, regardless of status code.
fn finish(r: std::result::Result<ureq::Response, ureq::Error>) -> Result<(u16, String)> {
    match r {
        Ok(resp) => {
            let code = resp.status();
            Ok((code, resp.into_string().unwrap_or_default()))
        }
        Err(ureq::Error::Status(code, resp)) => Ok((code, resp.into_string().unwrap_or_default())),
        Err(ureq::Error::Transport(t)) => err(format!("connection failed: {t}")),
    }
}

fn xml_tag(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let s = xml.find(&open)? + open.len();
    let e = xml[s..].find(&close)? + s;
    Some(xml[s..e].to_string())
}

/// Solve the login challenge (v2 = PBKDF2-SHA256, else legacy MD5).
pub fn solve_challenge(challenge: &str, password: &str) -> String {
    if let Some(rest) = challenge.strip_prefix("2$") {
        let p: Vec<&str> = rest.split('$').collect();
        if p.len() == 4 {
            let it1: u32 = p[0].parse().unwrap_or(0);
            let it2: u32 = p[2].parse().unwrap_or(0);
            let s1 = hex::decode(p[1]).unwrap_or_default();
            let s2 = hex::decode(p[3]).unwrap_or_default();
            let mut h1 = [0u8; 32];
            let mut h2 = [0u8; 32];
            pbkdf2::pbkdf2_hmac::<sha2::Sha256>(password.as_bytes(), &s1, it1, &mut h1);
            pbkdf2::pbkdf2_hmac::<sha2::Sha256>(&h1, &s2, it2, &mut h2);
            return format!("{}${}", p[3], hex::encode(h2));
        }
    }
    use md5::{Digest, Md5};
    let utf16: Vec<u8> = format!("{challenge}-{password}")
        .encode_utf16()
        .flat_map(|c| (if c > 255 { 0x2e } else { c }).to_le_bytes())
        .collect();
    format!("{challenge}-{}", hex::encode(Md5::digest(&utf16)))
}

impl Client {
    pub fn new(host: &str, user: Option<String>, password: &str) -> Self {
        Client {
            host: host.to_string(),
            user: user.unwrap_or_default(),
            password: password.to_string(),
            sid: "0000000000000000".into(),
            agent: ureq::AgentBuilder::new()
                .timeout_connect(Duration::from_secs(5))
                .timeout(Duration::from_secs(30))
                .build(),
            quick: ureq::AgentBuilder::new()
                .timeout_connect(Duration::from_secs(2))
                .timeout(Duration::from_secs(3))
                .build(),
        }
    }

    fn url(&self, path: &str) -> String {
        format!("http://{}{}", self.host, path)
    }

    // ------------------------------------------------------------------ auth
    pub fn login(&mut self) -> Result<()> {
        let (_, xml) = finish(self.agent.get(&self.url("/login_sid.lua?version=2")).call())?;
        let block: u64 = xml_tag(&xml, "BlockTime").and_then(|s| s.parse().ok()).unwrap_or(0);
        if block > 0 {
            return err(format!("login blocked for {block}s (too many failed attempts)"));
        }
        if self.user.is_empty() {
            // <User last="1">name</User> = the user the UI pre-selects
            let re = regex_lite::Regex::new(r#"<User( last="1")?>([^<]*)</User>"#).unwrap();
            let mut first = None;
            for c in re.captures_iter(&xml) {
                let name = c[2].to_string();
                if c.get(1).is_some() {
                    first = Some(name);
                    break;
                }
                first.get_or_insert(name);
            }
            self.user = first.unwrap_or_default();
        }
        let challenge = xml_tag(&xml, "Challenge").ok_or_else(|| ApiError("no login challenge".into()))?;
        let response = solve_challenge(&challenge, &self.password);
        let (_, xml) = finish(
            self.agent
                .post(&self.url("/login_sid.lua?version=2"))
                .send_form(&[("username", &self.user), ("response", &response)]),
        )?;
        let sid = xml_tag(&xml, "SID").unwrap_or_default();
        if sid.is_empty() || sid.chars().all(|c| c == '0') {
            return err(format!("login failed for user '{}' – wrong password?", self.user));
        }
        self.sid = sid;
        Ok(())
    }

    pub fn logout(&self) {
        let _ = self
            .quick
            .post(&self.url("/login_sid.lua?version=2"))
            .send_form(&[("logout", "1"), ("sid", &self.sid)]);
    }

    /// True if the box answers HTTP at all (used while it reboots).
    pub fn reachable(&self) -> bool {
        matches!(self.quick.get(&self.url("/login_sid.lua?version=2")).call(), Ok(r) if r.status() == 200)
    }

    // ------------------------------------------------------------------ REST
    pub fn rest(&mut self, method: &str, path: &str, body: Option<&Value>) -> Result<Value> {
        self.rest_inner(method, path, body, true)
    }

    fn rest_inner(&mut self, method: &str, path: &str, body: Option<&Value>, retry: bool) -> Result<Value> {
        let req = self
            .agent
            .request(method, &self.url(&format!("/api/v0/generic/{path}")))
            .set("AUTHORIZATION", &format!("AVM-SID {}", self.sid))
            .set("Content-Type", "application/json");
        let (code, text) = finish(match body {
            Some(b) => req.send_string(&b.to_string()),
            None => req.call(),
        })?;
        if (code == 401 || code == 403) && retry {
            self.login()?;
            return self.rest_inner(method, path, body, false);
        }
        let js: Value = if text.trim().is_empty() {
            Value::Object(Default::default())
        } else {
            serde_json::from_str(&text).unwrap_or(Value::Null)
        };
        if let Some(errs) = js.get("errors").and_then(Value::as_array) {
            let mut msg = errs
                .iter()
                .map(|e| {
                    let m = e.get("message").and_then(Value::as_str).unwrap_or("?");
                    match e.get("field").and_then(Value::as_str) {
                        Some(f) => format!("{m} ({f})"),
                        None => m.to_string(),
                    }
                })
                .collect::<Vec<_>>()
                .join("; ");
            if text.to_lowercase().contains("two") && text.to_lowercase().contains("factor") {
                msg.push_str(" – needs 2-factor confirmation on the box; use the web UI");
            }
            return err(msg);
        }
        if code >= 400 {
            return err(format!("HTTP {code}"));
        }
        Ok(js)
    }

    pub fn get(&mut self, path: &str) -> Result<Value> {
        self.rest("GET", path, None)
    }
    pub fn put(&mut self, path: &str, body: &Value) -> Result<Value> {
        self.rest("PUT", path, Some(body))
    }
    pub fn post(&mut self, path: &str, body: &Value) -> Result<Value> {
        self.rest("POST", path, Some(body))
    }
    pub fn delete(&mut self, path: &str) -> Result<Value> {
        self.rest("DELETE", path, None)
    }

    // ------------------------------------------------------------------ data.lua
    /// Load a classic UI page's data. Returns Value::Null if the page only
    /// renders HTML (no JSON data behind it).
    pub fn page(&mut self, pid: &str, extra: &[(&str, &str)]) -> Result<Value> {
        self.page_inner(pid, extra, true)
    }

    fn page_inner(&mut self, pid: &str, extra: &[(&str, &str)], retry: bool) -> Result<Value> {
        let text = if pid == "overview" {
            // overview is only served via GET
            let u = self.url(&format!("/data.lua?sid={}&page=overview&xhr=1&xhrId=all&lang=de", self.sid));
            finish(self.agent.get(&u).call())?.1
        } else {
            let sid = self.sid.clone();
            let mut form: Vec<(&str, &str)> =
                vec![("xhr", "1"), ("sid", &sid), ("lang", "de"), ("page", pid), ("xhrId", "all")];
            form.extend_from_slice(extra);
            finish(self.agent.post(&self.url("/data.lua")).send_form(&form))?.1
        };
        let t = text.trim_start();
        if t.starts_with('{') {
            return serde_json::from_str(t).map_err(|e| ApiError(format!("bad JSON from {pid}: {e}")));
        }
        // The login page means our session died.
        if t.starts_with("<!DOCTYPE") && t.contains("html2-login.js") {
            if retry {
                self.login()?;
                return self.page_inner(pid, extra, false);
            }
            return err("session rejected by data.lua");
        }
        Ok(Value::Null)
    }

    /// All pages of the classic web UI: (pid, lua file, route)
    pub fn page_index(&self) -> Result<Vec<(String, String, String)>> {
        let (_, html) = finish(self.agent.get(&self.url(&format!("/?sid={}", self.sid))).call())?;
        let re = regex_lite::Regex::new(r#""([A-Za-z0-9_]+)":\{([^{}]*"lua":"[^"]+"[^{}]*)\}"#).unwrap();
        let lua = regex_lite::Regex::new(r#""lua":"([^"]+)""#).unwrap();
        let route = regex_lite::Regex::new(r#""route":"([^"]+)""#).unwrap();
        let mut out: Vec<(String, String, String)> = re
            .captures_iter(&html)
            .map(|c| {
                let body = &c[2];
                let l = lua.captures(body).map(|m| m[1].replace("\\/", "/")).unwrap_or_default();
                let r = route.captures(body).map(|m| m[1].replace("\\/", "/")).unwrap_or_default();
                (c[1].to_string(), l, r)
            })
            .collect();
        out.sort_by(|a, b| a.1.cmp(&b.1));
        out.dedup_by(|a, b| a.0 == b.0);
        Ok(out)
    }

    pub fn product_name(&self) -> String {
        finish(self.agent.get(&self.url("/")).call())
            .ok()
            .and_then(|(_, html)| {
                let re = regex_lite::Regex::new(r#""PRODUKT_NAME":"([^"]+)""#).unwrap();
                re.captures(&html).map(|c| c[1].to_string())
            })
            .unwrap_or_else(|| "FRITZ!Box".into())
    }

    // ------------------------------------------------------------------ reboot
    /// Trigger a reboot the same way the web UI's "System > Backup > Restart"
    /// button does: arm it via data.lua, then fire reboot.lua.
    pub fn reboot(&mut self) -> Result<()> {
        let armed = self.page("reboot", &[("reboot", "1")])?;
        let ok = armed.pointer("/data/reboot").and_then(Value::as_str) == Some("ok");
        if !ok {
            return err(format!(
                "box did not accept the restart request: {}",
                armed.get("data").map(|d| d.to_string()).unwrap_or_else(|| "no data".into())
            ));
        }
        let sid = self.sid.clone();
        // the box may drop the connection while answering – that's fine
        let _ = self.agent.post(&self.url("/reboot.lua")).send_form(&[
            ("ajax", "1"),
            ("sid", &sid),
            ("no_sidrenew", "1"),
            ("xhr", "1"),
            ("useajax", "1"),
        ]);
        Ok(())
    }
}

// ---------------------------------------------------------------------- helpers
pub fn s<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

pub fn on(v: &Value, key: &str) -> bool {
    match v.get(key) {
        Some(Value::String(s)) => s == "1",
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_i64() == Some(1),
        _ => false,
    }
}

pub fn arr<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v.get(key).and_then(Value::as_array).map(|a| a.as_slice()).unwrap_or(&[])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pbkdf2_challenge_matches_avm_example() {
        // Example from AVM's "Session-ID" technical note.
        let c = "2$10000$5A1711$2000$5A1722";
        assert_eq!(
            solve_challenge(c, "1example!"),
            "5A1722$1798a1672bca7c6463d6b245f82b53703b0f50813401b03e4045a5861e689adb"
        );
    }

    #[test]
    fn md5_challenge_matches_avm_example() {
        assert_eq!(solve_challenge("1234567z", "äbc"), "1234567z-9e224a41eeefa284df7bb0f26c2913e2");
    }
}
