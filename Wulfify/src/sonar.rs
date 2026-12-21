// Output device switch for SteelSeries GG (Sonar).
//
// Sonar sends each of its channels (Game, Chat, Media, Aux) to a real output device. Wulfify plays into
// one of those channels (set in GG, for example Aux), and this switches the real device behind that
// channel, the same way GG's own window does. GG does not document this; it is the same local web
// interface other tools use:
//   1. C:\ProgramData\SteelSeries\GG\coreProps.json has GG's local address ("ggEncryptedAddress").
//   2. https://<that>/subApps tells where Sonar listens (its port changes every time GG starts).
//   3. <sonar>/audioDevices lists the devices, <sonar>/classicRedirections which device each channel uses,
//      and PUT <sonar>/classicRedirections/<channel>/deviceId/<id> switches it.
// In Sonar's streamer mode the personal (monitoring) mix device is switched instead.

use std::time::Duration;

#[derive(Clone, PartialEq)]
pub struct Device {
    pub id: String,
    pub name: String,
}

pub struct State {
    pub devices: Vec<Device>,
    // Device id the channel uses now.
    pub current: String,
    pub streamer: bool,
}

fn agent() -> ureq::Agent {
    let mut b = ureq::AgentBuilder::new().timeout(Duration::from_secs(4));
    // GG's own address uses a certificate made on this PC, which no browser would trust; it is only ever
    // 127.0.0.1, so it is accepted here.
    if let Ok(tls) = native_tls::TlsConnector::builder().danger_accept_invalid_certs(true).danger_accept_invalid_hostnames(true).build() {
        b = b.tls_connector(std::sync::Arc::new(tls));
    }
    b.build()
}

fn core_props() -> std::path::PathBuf {
    let base = std::env::var("ProgramData").unwrap_or_else(|_| r"C:\ProgramData".into());
    std::path::Path::new(&base).join("SteelSeries").join("GG").join("coreProps.json")
}

// Is SteelSeries GG installed on this PC? (Cheap: only checks for its file.)
pub fn installed() -> bool { core_props().is_file() }

// Sonar's local address, for example http://127.0.0.1:61234
fn sonar_base(a: &ureq::Agent) -> Result<String, String> {
    let text = std::fs::read_to_string(core_props()).map_err(|_| "SteelSeries GG is not installed".to_string())?;
    let v: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let gg = v.get("ggEncryptedAddress").and_then(|x| x.as_str()).ok_or("GG address not found")?;
    if !(gg.starts_with("127.0.0.1:") || gg.starts_with("localhost:")) { return Err("unexpected GG address".into()); }
    let sub: serde_json::Value = a.get(&format!("https://{gg}/subApps")).call().map_err(|_| "SteelSeries GG is not running".to_string())?
        .into_json().map_err(|e| e.to_string())?;
    let sonar = sub.get("subApps").and_then(|s| s.get("sonar")).ok_or("Sonar not found in GG")?;
    if sonar.get("isRunning").and_then(|x| x.as_bool()) != Some(true) { return Err("Sonar is not running".into()); }
    let addr = sonar.get("metadata").and_then(|m| m.get("webServerAddress")).and_then(|x| x.as_str()).ok_or("Sonar is starting")?;
    let addr = addr.trim_end_matches('/').to_string();
    if !(addr.starts_with("http://127.0.0.1:") || addr.starts_with("http://localhost:")) { return Err("unexpected Sonar address".into()); }
    Ok(addr)
}

fn enc(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { o.push(b as char); } else { o.push_str(&format!("%{b:02X}")); }
    }
    o
}

fn streamer(a: &ureq::Agent, base: &str) -> bool {
    a.get(&format!("{base}/mode")).call().ok().and_then(|r| r.into_string().ok()).map_or(false, |m| m.contains("stream"))
}

// The real output devices and the one `channel` ("aux", "media", "game", "chat") is using now.
pub fn state(channel: &str) -> Result<State, String> {
    let a = agent();
    let base = sonar_base(&a)?;
    let list: serde_json::Value = a.get(&format!("{base}/audioDevices")).call().map_err(|e| e.to_string())?.into_json().map_err(|e| e.to_string())?;
    let mut devices: Vec<Device> = list.as_array().map(|arr| arr.iter().filter(|d| {
        d.get("dataFlow").and_then(|x| x.as_str()) == Some("render") && d.get("isVad").and_then(|x| x.as_bool()) != Some(true)
    }).filter_map(|d| Some(Device {
        id: d.get("id")?.as_str()?.to_string(),
        name: d.get("friendlyName").and_then(|x| x.as_str()).unwrap_or("Device").to_string(),
    })).collect()).unwrap_or_default();
    devices.sort_by(|x, y| x.name.to_lowercase().cmp(&y.name.to_lowercase()));
    let stream = streamer(&a, &base);
    let current = if stream {
        let v: serde_json::Value = a.get(&format!("{base}/streamRedirections")).call().map_err(|e| e.to_string())?.into_json().map_err(|e| e.to_string())?;
        v.as_array().and_then(|arr| arr.iter().find(|r| r.get("streamRedirectionId").and_then(|x| x.as_str()) == Some("monitoring")))
            .and_then(|r| r.get("deviceId")).and_then(|x| x.as_str()).unwrap_or("").to_string()
    } else {
        let v: serde_json::Value = a.get(&format!("{base}/classicRedirections")).call().map_err(|e| e.to_string())?.into_json().map_err(|e| e.to_string())?;
        v.as_array().and_then(|arr| arr.iter().find(|r| r.get("id").and_then(|x| x.as_str()) == Some(channel)))
            .and_then(|r| r.get("deviceId")).and_then(|x| x.as_str()).unwrap_or("").to_string()
    };
    Ok(State { devices, current, streamer: stream })
}

// Sends `channel` to the device with this id.
pub fn set(channel: &str, device_id: &str) -> Result<(), String> {
    let a = agent();
    let base = sonar_base(&a)?;
    let url = if streamer(&a, &base) {
        format!("{base}/streamRedirections/monitoring/deviceId/{}", enc(device_id))
    } else {
        format!("{base}/classicRedirections/{channel}/deviceId/{}", enc(device_id))
    };
    a.put(&url).call().map(|_| ()).map_err(|e| e.to_string())
}
