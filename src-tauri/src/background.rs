//! Work that goes on while the window is closed or hidden: connecting to the last
//! device, collecting its changes, the tray tooltip and the low battery alert.

use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter, Manager};

use crate::protocol::wf1000xm3::{BatteryCell, DeviceState};
use crate::{connect_to, toast, AppState, AutoConnect, Status};

const TICK: Duration = Duration::from_secs(2);
/// Wait after a failed attempt, for example while a phone app holds the connection
const RETRY: Duration = Duration::from_secs(15);
const LOW: u8 = 20;
/// The level has to recover past this before another alert
const RECOVERED: u8 = 30;

pub fn start(app: AppHandle) {
    std::thread::spawn(move || {
        let mut watcher = Watcher::default();
        loop {
            tauri::async_runtime::block_on(watcher.tick(&app));
            std::thread::sleep(TICK);
        }
    });
}

/// Send the current status to the window.
pub async fn publish(app: &AppHandle) {
    let _ = app.emit("status", app.state::<AppState>().status().await);
}

#[derive(Default)]
struct Watcher {
    retry_at: Option<Instant>,
    last: Option<String>,
    tooltip: String,
    alerts: LowBattery,
}

impl Watcher {
    async fn tick(&mut self, app: &AppHandle) {
        let state = app.state::<AppState>();
        state.ensure_bluetooth().await;

        if let Some(Err(e)) = state.with_wf_xm3(|s, c| s.poll(c)).await {
            tracing::debug!("Poll failed: {}", e);
        }
        if state.device().await.is_none() {
            self.reconnect(&state).await;
        }

        let status = state.status().await;
        let json = serde_json::to_string(&status).ok();
        if json != self.last {
            let _ = app.emit("status", &status);
            self.last = json;
        }
        self.update_tooltip(app, &status);

        let alerts = self.alerts.check(status.live.as_ref());
        if !alerts.is_empty() && state.settings().low_battery_alert {
            let id = &app.config().identifier;
            if let Err(e) = toast::show(id, "Batería baja", &alerts.join("\n")) {
                tracing::warn!("Could not show the notification: {}", e);
            }
        }
    }

    async fn reconnect(&mut self, state: &AppState) {
        let settings = state.settings();
        let mode = state.auto_connect();
        let Some(device) = settings.last_device.filter(|_| settings.auto_connect) else {
            return;
        };
        if mode == AutoConnect::Paused {
            return;
        }
        // Only when Windows already has them connected: dialing absent headphones
        // would hold the Bluetooth connection for many seconds.
        if !state.is_present(&device.address).await {
            state.set_auto_connect(AutoConnect::On);
            self.retry_at = None;
            return;
        }
        if mode == AutoConnect::AfterLeaving || self.retry_at.is_some_and(|t| Instant::now() < t) {
            return;
        }
        if let Err(e) = connect_to(state, &device.address, Some(&device.name), true).await {
            tracing::info!("Automatic connection failed: {}", e);
            self.retry_at = Some(Instant::now() + RETRY);
        }
    }

    fn update_tooltip(&mut self, app: &AppHandle, status: &Status) {
        let text = tooltip(status);
        if text != self.tooltip {
            if let Some(tray) = app.tray_by_id("main") {
                let _ = tray.set_tooltip(Some(&text));
            }
            self.tooltip = text;
        }
    }
}

fn tooltip(status: &Status) -> String {
    let Some(device) = &status.device else {
        return "Sony Headphones: sin conexión".to_string();
    };
    let Some(live) = &status.live else {
        return device.name.clone();
    };
    let levels: Vec<String> = parts(live)
        .into_iter()
        .filter_map(|(name, _, cell)| cell.map(|c| format!("{} {} %", name, c.level)))
        .collect();
    if levels.is_empty() {
        device.name.clone()
    } else {
        format!("{}\n{}", device.name, levels.join(" · "))
    }
}

fn parts(live: &DeviceState) -> [(&'static str, &'static str, Option<&BatteryCell>); 3] {
    [
        ("Izq.", "Auricular izquierdo", live.battery_left.as_ref()),
        ("Der.", "Auricular derecho", live.battery_right.as_ref()),
        ("Estuche", "Estuche", live.battery_case.as_ref()),
    ]
}

/// Alerts once per part until it is charged again.
#[derive(Default)]
struct LowBattery {
    alerted: [bool; 3],
}

impl LowBattery {
    fn check(&mut self, live: Option<&DeviceState>) -> Vec<String> {
        let mut alerts = Vec::new();
        let Some(live) = live else { return alerts };
        for (alerted, (_, name, cell)) in self.alerted.iter_mut().zip(parts(live)) {
            let Some(cell) = cell else { continue };
            if cell.charging || cell.level >= RECOVERED {
                *alerted = false;
            } else if cell.level <= LOW && !*alerted {
                *alerted = true;
                alerts.push(format!("{}: {} %", name, cell.level));
            }
        }
        alerts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn left(level: u8, charging: bool) -> DeviceState {
        DeviceState {
            battery_left: Some(BatteryCell { level, charging }),
            ..Default::default()
        }
    }

    #[test]
    fn low_battery_alerts_once_until_charged() {
        let mut low = LowBattery::default();
        assert!(low.check(Some(&left(40, false))).is_empty());
        assert_eq!(low.check(Some(&left(20, false))), ["Auricular izquierdo: 20 %"]);
        assert!(low.check(Some(&left(10, false))).is_empty());
        // Losing the connection or the reading does not repeat it
        assert!(low.check(None).is_empty());
        assert!(low.check(Some(&DeviceState::default())).is_empty());
        assert!(low.check(Some(&left(20, false))).is_empty());
        // Charging does not alert, and arms it again
        assert!(low.check(Some(&left(15, true))).is_empty());
        assert_eq!(low.check(Some(&left(15, false))).len(), 1);
    }
}
