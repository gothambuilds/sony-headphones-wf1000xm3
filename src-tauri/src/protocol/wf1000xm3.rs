//! WF-1000XM3 support (V1 protocol).
//!
//! These earbuds use different payloads from the newer models, and they answer a
//! request with two separate frames: an ACK first and the data afterwards. A
//! `Session` keeps the receive buffer and sequence number between requests and
//! only reports values the earbuds actually sent.
//!
//! Byte values were taken from Gadgetbridge's implementation of the V1 protocol:
//! https://codeberg.org/Freeyourgadget/Gadgetbridge

use std::time::{Duration, Instant};

use serde::Serialize;

use super::codec::{
    be_bytes_to_u32, calculate_checksum, extract_message, package_for_bluetooth, unescape_specials,
};
use super::constants::{AncMode, DataType, START_MARKER};
use crate::bluetooth::{BluetoothConnector, BluetoothError};

const FRAME_ACK: u8 = 0x01;
const FRAME_COMMAND: u8 = 0x0C;

const REPLY_TIMEOUT: Duration = Duration::from_millis(1000);
const SETTLE_TIME: Duration = Duration::from_millis(150);
const BATTERY_INTERVAL: Duration = Duration::from_secs(60);
const INIT_RETRY_INTERVAL: Duration = Duration::from_secs(15);
const MAX_AMBIENT_LEVEL: u8 = 20;
const MAX_BUFFER: usize = 8192;

const EQ_PRESETS: [(u8, &str); 12] = [
    (0x00, "off"),
    (0x10, "bright"),
    (0x11, "excited"),
    (0x12, "mellow"),
    (0x13, "relaxed"),
    (0x14, "vocal"),
    (0x15, "treble"),
    (0x16, "bass"),
    (0x17, "speech"),
    (0xA0, "manual"),
    (0xA1, "custom1"),
    (0xA2, "custom2"),
];

const TOUCH_MODES: [(u8, &str); 4] = [
    (0xFF, "off"),
    (0x00, "noise"),
    (0x10, "volume"),
    (0x20, "playback"),
];

/// Presets whose curve can be edited
const EDITABLE: [&str; 3] = ["manual", "custom1", "custom2"];

// ============================================================================
// State reported by the earbuds. `None` means "not reported".
// ============================================================================

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BatteryCell {
    pub level: u8,
    pub charging: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AncState {
    /// "off", "nc", "ambient" or "wind"
    pub mode: &'static str,
    pub level: u8,
    pub focus_on_voice: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EqState {
    pub preset: &'static str,
    /// Clear Bass followed by the five bands, 0-20 (10 is flat). Presets use both:
    /// "bass" only raises Clear Bass.
    pub bands: Option<Vec<u8>>,
}

/// What tapping each earbud does
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TouchState {
    pub left: &'static str,
    pub right: &'static str,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct DeviceState {
    pub battery_left: Option<BatteryCell>,
    pub battery_right: Option<BatteryCell>,
    pub battery_case: Option<BatteryCell>,
    pub anc: Option<AncState>,
    pub eq: Option<EqState>,
    pub dsee: Option<bool>,
    pub pause_when_removed: Option<bool>,
    pub touch: Option<TouchState>,
}

impl DeviceState {
    /// Update from a command payload. Anything malformed is ignored.
    fn apply(&mut self, p: &[u8]) {
        match p {
            [0x11 | 0x13, 0x01, l, lc, r, rc, ..] => {
                self.battery_left = battery_cell(*l, *lc);
                self.battery_right = battery_cell(*r, *rc);
            }
            [0x11 | 0x13, 0x02, level, charging, ..] => {
                self.battery_case = battery_cell(*level, *charging);
            }
            [0x67 | 0x69, 0x02, enabled, kind, value, _, focus @ 0..=1, level @ 0..=MAX_AMBIENT_LEVEL] => {
                let mode = match (enabled, kind, value) {
                    (0, _, _) => "off",
                    (1, 0 | 2, 0) => "ambient",
                    (1, 0, 1) | (1, 2, 2) => "nc",
                    (1, 2, 1) => "wind",
                    _ => return,
                };
                self.anc = Some(AncState {
                    mode,
                    level: *level,
                    focus_on_voice: *focus == 1,
                });
            }
            [0x57 | 0x59, 0x01, code, rest @ ..] => {
                let preset = EQ_PRESETS
                    .iter()
                    .find(|(c, _)| c == code)
                    .map_or("unknown", |(_, name)| *name);
                // rest: band count, clear bass, five bands
                let bands = (rest.len() == 7 && rest[1..].iter().all(|b| *b <= 20))
                    .then(|| rest[1..].to_vec());
                self.eq = Some(EqState { preset, bands });
            }
            [0xE7 | 0xE9, 0x02, _, value @ 0..=1] => self.dsee = Some(*value == 1),
            [0xF7 | 0xF9, 0x03, _, value @ 0..=1] => {
                self.pause_when_removed = Some(*value == 1);
            }
            [0xF7 | 0xF9, 0x06, _, left, right] => {
                self.touch = Some(TouchState {
                    left: touch_name(*left),
                    right: touch_name(*right),
                });
            }
            _ => {}
        }
    }
}

fn touch_name(code: u8) -> &'static str {
    TOUCH_MODES
        .iter()
        .find(|(c, _)| *c == code)
        .map_or("unknown", |(_, name)| *name)
}

fn touch_code(name: &str) -> Result<u8, String> {
    TOUCH_MODES
        .iter()
        .find(|(_, n)| *n == name)
        .map(|(code, _)| *code)
        .ok_or_else(|| "Función táctil desconocida".to_string())
}

/// A level of 0 means that part is not connected right now.
fn battery_cell(level: u8, charging: u8) -> Option<BatteryCell> {
    (1..=100).contains(&level).then_some(BatteryCell {
        level,
        charging: charging == 1,
    })
}

// ============================================================================
// Command payloads
// ============================================================================

fn build_anc(mode: AncMode) -> Vec<u8> {
    let (enabled, value, focus, level) = match mode {
        AncMode::Off => (0x00, 0x00, false, 0),
        AncMode::NoiseCancelling => (0x11, 0x02, false, 0),
        AncMode::AmbientSound { level, focus_on_voice } => {
            (0x11, 0x00, focus_on_voice, level.min(MAX_AMBIENT_LEVEL))
        }
    };
    vec![0x68, 0x02, enabled, 0x02, value, 0x01, focus as u8, level]
}

fn build_eq_preset(name: &str) -> Option<Vec<u8>> {
    EQ_PRESETS
        .iter()
        .find(|(_, n)| *n == name)
        .map(|(code, _)| vec![0x58, 0x01, *code, 0x00])
}

const WIND_REDUCTION: [u8; 8] = [0x68, 0x02, 0x11, 0x02, 0x01, 0x01, 0x00, 0x00];

/// Clear Bass and the five bands, for the custom preset in use
fn build_eq_bands(bands: &[u8; 6]) -> Vec<u8> {
    let mut payload = vec![0x58, 0x01, 0xFF, 0x06];
    payload.extend(bands.iter().map(|b| (*b).min(20)));
    payload
}

fn build_dsee(enabled: bool) -> Vec<u8> {
    vec![0xE8, 0x02, 0x00, enabled as u8]
}

/// Decode one complete frame into (type, sequence, payload), rejecting corrupt ones.
fn decode_frame(raw: &[u8]) -> Option<(u8, u8, Vec<u8>)> {
    // If a frame was cut short, resynchronise on the last start marker.
    let start = raw.iter().rposition(|b| *b == START_MARKER)?;
    let body = unescape_specials(raw.get(start + 1..raw.len() - 1)?).ok()?;
    if body.len() < 7 {
        return None;
    }
    let (content, checksum) = body.split_at(body.len() - 1);
    if calculate_checksum(content) != checksum[0]
        || be_bytes_to_u32(&content[2..6]) as usize != content.len() - 6
    {
        return None;
    }
    Some((content[0], content[1], content[6..].to_vec()))
}

// ============================================================================
// Session
// ============================================================================

#[derive(Debug, Clone, Copy, Default)]
struct Outcome {
    acked: bool,
    replied: bool,
}

type Matcher = fn(&[u8]) -> bool;
type Conn<'a> = &'a mut dyn BluetoothConnector;

#[derive(Default)]
pub struct Session {
    rx: Vec<u8>,
    seq: u8,
    initialized: bool,
    last_init: Option<Instant>,
    last_battery: Option<Instant>,
    last_ambient: Option<(u8, bool)>,
    state: DeviceState,
}

impl Session {
    pub fn new() -> Self {
        Self::default()
    }

    /// Last values received, without asking the earbuds
    pub fn state(&self) -> &DeviceState {
        &self.state
    }

    /// The mode after the current one: noise cancelling, ambient sound, off
    pub fn next_mode(&self) -> AncMode {
        match self.state.anc.as_ref().map(|a| a.mode) {
            Some("nc") => {
                let (level, focus_on_voice) = self.last_ambient.unwrap_or((MAX_AMBIENT_LEVEL, false));
                AncMode::AmbientSound { level, focus_on_voice }
            }
            Some("ambient") => AncMode::Off,
            _ => AncMode::NoiseCancelling,
        }
    }

    /// Read every setting from the earbuds.
    pub fn refresh(&mut self, conn: Conn) -> Result<DeviceState, String> {
        if !self.initialized {
            self.last_init = Some(Instant::now());
            let r = self.exchange(conn, &[0x00, 0x00], Some(|p| p.first() == Some(&0x01)))?;
            if !r.acked && !r.replied {
                return Err("Los auriculares no responden".to_string());
            }
            self.initialized = true;
        }
        self.read_batteries(conn)?;
        self.read_anc(conn)?;
        self.read_eq(conn)?;
        self.read_dsee(conn)?;
        self.read_pause(conn)?;
        self.read_touch(conn)?;
        Ok(self.state.clone())
    }

    /// Pick up changes the earbuds announced, and re-read the battery now and then.
    pub fn poll(&mut self, conn: Conn) -> Result<DeviceState, String> {
        let elapsed = |t: Option<Instant>, d| t.map_or(true, |t: Instant| t.elapsed() >= d);
        if !self.initialized {
            if elapsed(self.last_init, INIT_RETRY_INTERVAL) {
                return self.refresh(conn);
            }
            return Ok(self.state.clone());
        }
        self.receive_for(conn, Duration::ZERO)?;
        if elapsed(self.last_battery, BATTERY_INTERVAL) {
            self.read_batteries(conn)?;
        }
        Ok(self.state.clone())
    }

    pub fn set_anc(&mut self, conn: Conn, mode: AncMode) -> Result<String, String> {
        let matches = move |s: &DeviceState| {
            s.anc.as_ref().map(|a| match mode {
                AncMode::Off => a.mode == "off",
                AncMode::NoiseCancelling => a.mode == "nc",
                AncMode::AmbientSound { level, .. } => {
                    a.mode == "ambient" && a.level == level.min(MAX_AMBIENT_LEVEL)
                }
            })
        };
        self.set(conn, &build_anc(mode), Self::read_anc, &matches)
    }

    pub fn set_wind_reduction(&mut self, conn: Conn) -> Result<String, String> {
        let matches = |s: &DeviceState| s.anc.as_ref().map(|a| a.mode == "wind");
        self.set(conn, &WIND_REDUCTION, Self::read_anc, &matches)
    }

    /// Change the curve. A fixed preset cannot be edited, so it switches to "manual".
    pub fn set_eq_bands(&mut self, conn: Conn, bands: [u8; 6]) -> Result<String, String> {
        let editable = self.state.eq.as_ref().is_some_and(|e| EDITABLE.contains(&e.preset));
        if !editable {
            self.set_eq_preset(conn, "manual")?;
        }
        let bands = bands.map(|b| b.min(20));
        let matches = move |s: &DeviceState| {
            let sent = s.eq.as_ref()?.bands.as_ref()?;
            Some(sent[..] == bands[..])
        };
        self.set(conn, &build_eq_bands(&bands), Self::read_eq, &matches)
    }

    pub fn set_pause_when_removed(&mut self, conn: Conn, on: bool) -> Result<String, String> {
        let matches = move |s: &DeviceState| s.pause_when_removed.map(|p| p == on);
        self.set(conn, &[0xF8, 0x03, 0x00, on as u8], Self::read_pause, &matches)
    }

    pub fn set_touch(&mut self, conn: Conn, left: &str, right: &str) -> Result<String, String> {
        let payload = [0xF8, 0x06, 0x02, touch_code(left)?, touch_code(right)?];
        let matches =
            |s: &DeviceState| s.touch.as_ref().map(|t| t.left == left && t.right == right);
        self.set(conn, &payload, Self::read_touch, &matches)
    }

    pub fn power_off(&mut self, conn: Conn) -> Result<String, String> {
        if self.exchange(conn, &[0x22, 0x00, 0x01], None)?.acked {
            Ok("Applied".to_string())
        } else {
            Err("Los auriculares no respondieron al apagado".to_string())
        }
    }

    pub fn set_eq_preset(&mut self, conn: Conn, name: &str) -> Result<String, String> {
        let payload = build_eq_preset(name)
            .ok_or_else(|| "Este ecualizador no está disponible en los WF-1000XM3".to_string())?;
        let matches = |s: &DeviceState| s.eq.as_ref().map(|e| e.preset == name);
        self.set(conn, &payload, Self::read_eq, &matches)
    }

    pub fn set_dsee(&mut self, conn: Conn, enabled: bool) -> Result<String, String> {
        let matches = move |s: &DeviceState| s.dsee.map(|d| d == enabled);
        self.set(conn, &build_dsee(enabled), Self::read_dsee, &matches)
    }

    /// Send a setting, then read it back to check it was applied.
    fn set(
        &mut self,
        conn: Conn,
        payload: &[u8],
        read: fn(&mut Self, Conn) -> Result<(), String>,
        matches: &dyn Fn(&DeviceState) -> Option<bool>,
    ) -> Result<String, String> {
        if !self.exchange(conn, payload, None)?.acked {
            return Err("Los auriculares no recibieron el cambio. Probá de nuevo".to_string());
        }
        // The first read can still return the previous value.
        for _ in 0..2 {
            self.receive_for(conn, SETTLE_TIME)?;
            read(self, conn)?;
            match matches(&self.state) {
                Some(true) => return Ok("Applied".to_string()),
                Some(false) => {}
                None => return Ok("Sent, but the earbuds did not confirm it".to_string()),
            }
        }
        Err("Los auriculares no aplicaron el cambio. Probá de nuevo".to_string())
    }

    fn read_batteries(&mut self, conn: Conn) -> Result<(), String> {
        self.last_battery = Some(Instant::now());
        let dual: Matcher = |p| matches!(p, [0x11 | 0x13, 0x01, _, _, _, _, ..]);
        if !self.exchange(conn, &[0x10, 0x01], Some(dual))?.replied {
            self.state.battery_left = None;
            self.state.battery_right = None;
        }
        let case: Matcher = |p| matches!(p, [0x11 | 0x13, 0x02, _, _, ..]);
        if !self.exchange(conn, &[0x10, 0x02], Some(case))?.replied {
            self.state.battery_case = None;
        }
        Ok(())
    }

    fn read_anc(&mut self, conn: Conn) -> Result<(), String> {
        self.state.anc = None;
        self.exchange(conn, &[0x66, 0x02], Some(|p| matches!(p, [0x67, 0x02, ..])))?;
        Ok(())
    }

    fn read_eq(&mut self, conn: Conn) -> Result<(), String> {
        self.state.eq = None;
        self.exchange(conn, &[0x56, 0x01], Some(|p| matches!(p, [0x57, 0x01, ..])))?;
        Ok(())
    }

    fn read_dsee(&mut self, conn: Conn) -> Result<(), String> {
        self.state.dsee = None;
        self.exchange(conn, &[0xE6, 0x02], Some(|p| matches!(p, [0xE7, 0x02, ..])))?;
        Ok(())
    }

    fn read_pause(&mut self, conn: Conn) -> Result<(), String> {
        self.state.pause_when_removed = None;
        self.exchange(conn, &[0xF6, 0x03], Some(|p| matches!(p, [0xF7, 0x03, ..])))?;
        Ok(())
    }

    fn read_touch(&mut self, conn: Conn) -> Result<(), String> {
        self.state.touch = None;
        self.exchange(conn, &[0xF6, 0x06], Some(|p| matches!(p, [0xF7, 0x06, ..])))?;
        Ok(())
    }

    /// Send a command and wait for its ACK, plus the data reply when `want` is given.
    /// Retransmits once, with the same sequence number, if nothing acknowledges it.
    fn exchange(
        &mut self,
        conn: Conn,
        payload: &[u8],
        want: Option<Matcher>,
    ) -> Result<Outcome, String> {
        // Leftovers must not be mistaken for the answer to this command.
        self.receive_for(conn, Duration::ZERO)?;
        let packet = package_for_bluetooth(payload, DataType::DataMdr, self.seq)
            .map_err(|e| e.to_string())?;

        let mut total = Outcome::default();
        for _ in 0..2 {
            conn.raw_send(&packet).map_err(describe)?;
            let deadline = Instant::now() + REPLY_TIMEOUT;
            loop {
                let got = self.process_frames(conn, want)?;
                total.acked |= got.acked;
                total.replied |= got.replied;
                if total.acked && (total.replied || want.is_none()) {
                    return Ok(total);
                }
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    break;
                }
                self.fill(conn, left)?;
            }
            if total.acked || total.replied {
                break;
            }
        }
        Ok(total)
    }

    /// Process whatever arrives during `duration` (zero: only what is already waiting).
    fn receive_for(&mut self, conn: Conn, duration: Duration) -> Result<(), String> {
        let deadline = Instant::now() + duration;
        // Bounded so a chatty device cannot hold us here.
        for _ in 0..64 {
            let left = deadline.saturating_duration_since(Instant::now());
            let received = self.fill(conn, left)?;
            self.process_frames(conn, None)?;
            if !received {
                break;
            }
        }
        Ok(())
    }

    fn fill(&mut self, conn: Conn, timeout: Duration) -> Result<bool, String> {
        let chunk = conn.raw_recv(timeout).map_err(describe)?;
        if self.rx.len() + chunk.len() > MAX_BUFFER {
            self.rx.clear();
        }
        self.rx.extend_from_slice(&chunk);
        Ok(!chunk.is_empty())
    }

    fn process_frames(&mut self, conn: Conn, want: Option<Matcher>) -> Result<Outcome, String> {
        let mut outcome = Outcome::default();
        while let Some((raw, rest)) = extract_message(&self.rx) {
            self.rx = rest;
            let Some((kind, seq, payload)) = decode_frame(&raw) else {
                tracing::warn!("Ignoring corrupt frame: {:02X?}", raw);
                continue;
            };
            if kind == FRAME_ACK {
                // An ACK carries the next sequence number; a repeated one is stale.
                if seq <= 1 && seq != self.seq {
                    self.seq = seq;
                    outcome.acked = true;
                }
                continue;
            }
            // Everything except an ACK has to be acknowledged.
            let ack = package_for_bluetooth(&[], DataType::Ack, 1 - (seq & 1))
                .map_err(|e| e.to_string())?;
            conn.raw_send(&ack).map_err(describe)?;
            if kind == FRAME_COMMAND {
                self.state.apply(&payload);
                if let Some(anc) = self.state.anc.as_ref().filter(|a| a.mode == "ambient") {
                    self.last_ambient = Some((anc.level, anc.focus_on_voice));
                }
                outcome.replied |= want.is_some_and(|w| w(&payload));
            }
        }
        Ok(outcome)
    }
}

fn describe(e: BluetoothError) -> String {
    e.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bluetooth::{BluetoothResult, Device, DeviceResponse};
    use std::collections::VecDeque;

    /// Simulated earbuds: ACKs each command, then replies from its own settings.
    struct FakeEarbuds {
        out: VecDeque<Vec<u8>>,
        commands: Vec<(u8, Vec<u8>)>,
        acks: Vec<u8>,
        anc: [u8; 6],
        eq: u8,
        bands: [u8; 6],
        dsee: u8,
        pause: u8,
        touch: [u8; 2],
        silent: bool,
        ignore_sets: bool,
        drop_next: bool,
        answer_battery: bool,
        merge: bool,
    }

    impl FakeEarbuds {
        fn new() -> Self {
            Self {
                out: VecDeque::new(),
                commands: vec![],
                acks: vec![],
                anc: [0x01, 0x02, 0x02, 0x01, 0x00, 0x00],
                eq: 0x16,
                bands: [17, 10, 10, 10, 10, 10],
                dsee: 1,
                pause: 1,
                touch: [0x10, 0x20],
                silent: false,
                ignore_sets: false,
                drop_next: false,
                answer_battery: true,
                merge: false,
            }
        }

        fn frame(payload: &[u8], seq: u8) -> Vec<u8> {
            package_for_bluetooth(payload, DataType::DataMdr, seq).unwrap()
        }

        fn reply_to(&mut self, p: &[u8]) -> Option<Vec<u8>> {
            match p {
                [0x00, 0x00] => Some(vec![0x01, 0x00, 0x40, 0x10]),
                // 60, 61 and 62 are the bytes that need escaping
                [0x10, 0x01] if self.answer_battery => Some(vec![0x11, 0x01, 60, 0, 62, 1]),
                [0x10, 0x02] if self.answer_battery => Some(vec![0x11, 0x02, 61, 0]),
                [0x66, 0x02] => Some([&[0x67, 0x02], &self.anc[..]].concat()),
                [0x56, 0x01] => Some([&[0x57, 0x01, self.eq, 6], &self.bands[..]].concat()),
                [0xE6, 0x02] => Some(vec![0xE7, 0x02, 0x00, self.dsee]),
                [0x68, 0x02, rest @ ..] if !self.ignore_sets => {
                    self.anc.copy_from_slice(rest);
                    self.anc[0] = (rest[0] != 0) as u8;
                    None
                }
                [0xF6, 0x03] => Some(vec![0xF7, 0x03, 0x00, self.pause]),
                [0xF6, 0x06] => Some(vec![0xF7, 0x06, 0x02, self.touch[0], self.touch[1]]),
                [0x58, 0x01, code, 0x00] if !self.ignore_sets => {
                    self.eq = *code;
                    self.bands = [10; 6];
                    None
                }
                [0x58, 0x01, 0xFF, 0x06, bands @ ..] if !self.ignore_sets && self.eq >= 0xA0 => {
                    self.bands.copy_from_slice(bands);
                    None
                }
                [0xF8, 0x03, 0x00, v] if !self.ignore_sets => {
                    self.pause = *v;
                    None
                }
                [0xF8, 0x06, 0x02, l, r] if !self.ignore_sets => {
                    self.touch = [*l, *r];
                    None
                }
                [0xE8, 0x02, 0x00, v] if !self.ignore_sets => {
                    self.dsee = *v;
                    None
                }
                _ => None,
            }
        }
    }

    impl BluetoothConnector for FakeEarbuds {
        fn raw_send(&mut self, data: &[u8]) -> BluetoothResult<()> {
            let (kind, seq, payload) = decode_frame(data).expect("valid frame");
            if kind == FRAME_ACK {
                self.acks.push(seq);
                return Ok(());
            }
            self.commands.push((seq, payload.clone()));
            if self.silent || std::mem::take(&mut self.drop_next) {
                return Ok(());
            }
            let mut ack = package_for_bluetooth(&[], DataType::Ack, 1 - seq).unwrap();
            if let Some(reply) = self.reply_to(&payload) {
                let reply = Self::frame(&reply, 0);
                if self.merge {
                    // ACK and half of the reply together, the rest later
                    ack.extend_from_slice(&reply[..5]);
                    self.out.push_back(ack);
                    self.out.push_back(reply[5..].to_vec());
                    return Ok(());
                }
                self.out.push_back(ack);
                self.out.push_back(reply);
            } else {
                self.out.push_back(ack);
            }
            Ok(())
        }
        fn raw_recv(&mut self, timeout: Duration) -> BluetoothResult<Vec<u8>> {
            Ok(self.out.pop_front().unwrap_or_else(|| {
                std::thread::sleep(timeout);
                vec![]
            }))
        }
        fn supports_raw_io(&self) -> bool {
            true
        }
        fn discover_devices(&self) -> BluetoothResult<Vec<Device>> {
            unimplemented!()
        }
        fn connect(&mut self, _: &str) -> BluetoothResult<()> {
            unimplemented!()
        }
        fn connect_with_name(&mut self, _: &str, _: Option<&str>) -> BluetoothResult<()> {
            unimplemented!()
        }
        fn disconnect(&mut self) -> BluetoothResult<()> {
            unimplemented!()
        }
        fn send(&mut self, _: &[u8]) -> BluetoothResult<Option<u8>> {
            unimplemented!()
        }
        fn send_command(&mut self, _: &[u8]) -> BluetoothResult<DeviceResponse> {
            unimplemented!()
        }
        fn receive(&mut self) -> BluetoothResult<Vec<u8>> {
            unimplemented!()
        }
        fn is_connected(&self) -> bool {
            true
        }
        fn connected_device(&self) -> Option<&Device> {
            None
        }
    }

    fn check_full_state(s: &DeviceState) {
        let cell = |level, charging| Some(BatteryCell { level, charging });
        assert_eq!(s.battery_left, cell(60, false));
        assert_eq!(s.battery_right, cell(62, true));
        assert_eq!(s.battery_case, cell(61, false));
        assert_eq!(s.anc.as_ref().unwrap().mode, "nc");
        let eq = s.eq.as_ref().unwrap();
        assert_eq!((eq.preset, eq.bands.clone()), ("bass", Some(vec![17, 10, 10, 10, 10, 10])));
        assert_eq!(s.dsee, Some(true));
        assert_eq!(s.pause_when_removed, Some(true));
        assert_eq!(s.touch, Some(TouchState { left: "volume", right: "playback" }));
    }

    #[test]
    fn editing_the_curve_switches_to_manual_only_from_fixed_presets() {
        let mut dev = FakeEarbuds::new();
        let mut s = Session::new();
        s.refresh(&mut dev).unwrap();
        assert_eq!(s.set_eq_bands(&mut dev, [12, 0, 10, 20, 9, 60]).unwrap(), "Applied");
        let eq = s.state.eq.clone().unwrap();
        assert_eq!((eq.preset, eq.bands), ("manual", Some(vec![12, 0, 10, 20, 9, 20])));

        s.set_eq_preset(&mut dev, "custom2").unwrap();
        s.set_eq_bands(&mut dev, [11; 6]).unwrap();
        assert_eq!(s.state.eq.as_ref().unwrap().preset, "custom2");
    }

    #[test]
    fn touch_pause_and_wind_settings() {
        let mut dev = FakeEarbuds::new();
        let mut s = Session::new();
        s.refresh(&mut dev).unwrap();
        assert_eq!(s.set_touch(&mut dev, "off", "noise").unwrap(), "Applied");
        assert_eq!(dev.touch, [0xFF, 0x00]);
        assert!(s.set_touch(&mut dev, "off", "nada").is_err());
        assert_eq!(s.set_pause_when_removed(&mut dev, false).unwrap(), "Applied");
        assert_eq!(s.set_wind_reduction(&mut dev).unwrap(), "Applied");
        assert_eq!(s.state.anc.as_ref().unwrap().mode, "wind");
        assert!(s.power_off(&mut dev).is_ok());
    }

    #[test]
    fn cycling_modes_keeps_the_ambient_level() {
        let mut dev = FakeEarbuds::new();
        let mut s = Session::new();
        s.refresh(&mut dev).unwrap();
        let ambient = AncMode::AmbientSound { level: 7, focus_on_voice: true };
        s.set_anc(&mut dev, ambient).unwrap();
        let mut seen = vec![];
        for _ in 0..3 {
            let next = s.next_mode();
            s.set_anc(&mut dev, next).unwrap();
            seen.push(next);
        }
        assert_eq!(seen, [AncMode::Off, AncMode::NoiseCancelling, ambient]);
    }

    #[test]
    fn payloads_match_v1_protocol() {
        let ambient = |level| AncMode::AmbientSound { level, focus_on_voice: true };
        assert_eq!(build_anc(AncMode::Off), [0x68, 2, 0x00, 2, 0, 1, 0, 0]);
        assert_eq!(build_anc(AncMode::NoiseCancelling), [0x68, 2, 0x11, 2, 2, 1, 0, 0]);
        // Low levels must stay ambient sound
        assert_eq!(build_anc(ambient(0)), [0x68, 2, 0x11, 2, 0, 1, 1, 0]);
        assert_eq!(build_anc(ambient(1)), [0x68, 2, 0x11, 2, 0, 1, 1, 1]);
        assert_eq!(build_anc(ambient(99))[7], 20);
        assert_eq!(build_eq_preset("bass").unwrap(), [0x58, 1, 0x16, 0]);
        assert!(build_eq_preset("rock").is_none());
        assert_eq!(build_dsee(true), [0xE8, 2, 0, 1]);
    }

    #[test]
    fn refresh_reads_everything_and_alternates_sequence() {
        let mut dev = FakeEarbuds::new();
        let state = Session::new().refresh(&mut dev).unwrap();
        check_full_state(&state);
        let seqs: Vec<u8> = dev.commands.iter().map(|c| c.0).collect();
        assert_eq!(seqs, [0, 1, 0, 1, 0, 1, 0, 1]);
        // One ACK per data frame, none for the device's own ACKs
        assert_eq!(dev.acks, [1; 8]);
    }

    #[test]
    fn handles_merged_and_split_frames() {
        let mut dev = FakeEarbuds::new();
        dev.merge = true;
        check_full_state(&Session::new().refresh(&mut dev).unwrap());
    }

    #[test]
    fn missing_battery_is_reported_as_unavailable() {
        let mut dev = FakeEarbuds::new();
        dev.answer_battery = false;
        let state = Session::new().refresh(&mut dev).unwrap();
        assert_eq!(state.battery_left, None);
        assert_eq!(state.battery_case, None);
        assert!(state.anc.is_some());
    }

    #[test]
    fn settings_are_confirmed_by_reading_back() {
        let mut dev = FakeEarbuds::new();
        let mut s = Session::new();
        s.refresh(&mut dev).unwrap();
        let mode = AncMode::AmbientSound { level: 0, focus_on_voice: false };
        assert_eq!(s.set_anc(&mut dev, mode).unwrap(), "Applied");
        assert_eq!(s.state.anc.as_ref().unwrap().mode, "ambient");
        assert_eq!(s.set_eq_preset(&mut dev, "vocal").unwrap(), "Applied");
        assert_eq!(s.set_dsee(&mut dev, false).unwrap(), "Applied");
        assert_eq!(s.state.dsee, Some(false));
    }

    #[test]
    fn rejected_setting_is_an_error_and_keeps_real_value() {
        let mut dev = FakeEarbuds::new();
        dev.ignore_sets = true;
        let mut s = Session::new();
        assert!(s.set_dsee(&mut dev, false).is_err());
        assert_eq!(s.state.dsee, Some(true));
    }

    #[test]
    fn retransmits_with_same_sequence() {
        let mut dev = FakeEarbuds::new();
        dev.drop_next = true;
        let mut s = Session::new();
        assert!(s.exchange(&mut dev, &[0x10, 0x01], None).unwrap().acked);
        assert_eq!(dev.commands[0], dev.commands[1]);
    }

    #[test]
    fn silent_device_is_an_error() {
        let mut dev = FakeEarbuds::new();
        dev.silent = true;
        assert!(Session::new().refresh(&mut dev).is_err());
    }

    #[test]
    fn poll_picks_up_changes_made_on_the_earbuds() {
        let mut dev = FakeEarbuds::new();
        let mut s = Session::new();
        s.refresh(&mut dev).unwrap();
        dev.out.push_back(FakeEarbuds::frame(&[0x69, 2, 1, 2, 0, 1, 1, 15], 1));
        dev.out.push_back(FakeEarbuds::frame(&[0x13, 1, 0, 0, 50, 0], 0));
        let state = s.poll(&mut dev).unwrap();
        let anc = state.anc.unwrap();
        assert_eq!((anc.mode, anc.level, anc.focus_on_voice), ("ambient", 15, true));
        assert_eq!(state.battery_left, None);
        assert_eq!(state.battery_right.unwrap().level, 50);
    }

    #[test]
    fn corrupt_frames_are_ignored() {
        let mut frame = FakeEarbuds::frame(&[0xE7, 2, 0, 1], 0);
        assert!(decode_frame(&frame).is_some());
        frame[8] ^= 1;
        assert!(decode_frame(&frame).is_none());
        assert!(decode_frame(&[0x3E, 0x3C]).is_none());
    }
}
