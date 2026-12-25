//! Sony Headphones Client - Rust backend
//!
//! A modern desktop application for controlling Sony WH/WF series headphones.

pub mod bluetooth;
mod background;
mod media;
mod settings;
mod toast;
pub mod protocol;

use bluetooth::{BluetoothConnector, Device, DeviceResponse};
use protocol::{
    AncMode, BatteryStatus, DataType, EqPreset, HeadphoneModel, ModelCapabilities,
    ParsedResponse, SoundPositionPreset, SpeakToChatSensitivity, VptPresetId,
};
use serde::{Deserialize, Serialize};
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Manager, State, WindowEvent,
};
use tauri_plugin_autostart::ManagerExt as _;
use tauri_plugin_global_shortcut::{GlobalShortcutExt as _, ShortcutState};
use protocol::wf1000xm3;
use settings::{KnownDevice, Settings, Store};
use tokio::sync::{Mutex, RwLock};

/// Whether to connect to the last device without being asked
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) enum AutoConnect {
    #[default]
    On,
    /// The user disconnected or is choosing another device
    Paused,
    /// Just powered off: wait until they are gone, then connect when they return
    AfterLeaving,
}

/// Everything the window shows about the device
#[derive(Debug, Clone, Serialize)]
pub(crate) struct Status {
    pub device: Option<DeviceInfo>,
    pub capabilities: Option<CapabilitiesInfo>,
    /// Settings reported by the device, for models with `live_state`
    pub live: Option<wf1000xm3::DeviceState>,
    /// Name of the device the app is waiting to connect to
    pub waiting_for: Option<String>,
}

/// Application state managed by Tauri
pub struct AppState {
    connector: RwLock<Option<Box<dyn BluetoothConnector>>>,
    seq_number: RwLock<u8>,
    model: RwLock<Option<HeadphoneModel>>,
    capabilities: RwLock<Option<ModelCapabilities>>,
    /// Last known battery status (updated from device responses)
    battery_status: RwLock<Option<BatteryStatus>>,
    /// Present while a WF-1000XM3 is connected. Lock `connector` first.
    wf_xm3: Mutex<Option<wf1000xm3::Session>>,
    store: std::sync::Mutex<Store>,
    auto_connect: std::sync::Mutex<AutoConnect>,
}

impl AppState {
    pub fn new() -> Self {
        Self {
            connector: RwLock::new(None),
            seq_number: RwLock::new(0),
            model: RwLock::new(None),
            capabilities: RwLock::new(None),
            battery_status: RwLock::new(None),
            wf_xm3: Mutex::new(None),
            store: Default::default(),
            auto_connect: Default::default(),
        }
    }

    pub(crate) fn settings(&self) -> Settings {
        self.store.lock().unwrap().current.clone()
    }

    pub(crate) fn auto_connect(&self) -> AutoConnect {
        *self.auto_connect.lock().unwrap()
    }

    pub(crate) fn set_auto_connect(&self, value: AutoConnect) {
        *self.auto_connect.lock().unwrap() = value;
    }

    /// Create the Bluetooth connector if there is none yet
    pub(crate) async fn ensure_bluetooth(&self) {
        let mut connector = self.connector.write().await;
        if connector.is_none() {
            *connector = Some(bluetooth::create_connector().unwrap_or_else(|e| {
                // Mock mode, useful for testing without hardware
                tracing::warn!("Real Bluetooth failed ({}), falling back to mock mode", e);
                Box::new(bluetooth::mock::MockBluetoothConnector::new().expect("mock never fails"))
            }));
        }
    }

    pub(crate) async fn is_present(&self, address: &str) -> bool {
        let connector = self.connector.read().await;
        connector.as_ref().is_some_and(|c| c.is_device_present(address))
    }

    pub(crate) async fn device(&self) -> Option<DeviceInfo> {
        let connector = self.connector.read().await;
        connector.as_ref()?.connected_device().cloned().map(DeviceInfo::from)
    }

    pub(crate) async fn status(&self) -> Status {
        let device = self.device().await;
        let live = self.wf_xm3.lock().await.as_ref().map(|s| s.state().clone());
        let Some(device) = device else {
            let settings = self.settings();
            let waiting = settings.auto_connect && self.auto_connect() != AutoConnect::Paused;
            return Status {
                device: None,
                capabilities: None,
                live: None,
                waiting_for: settings.last_device.filter(|_| waiting).map(|d| d.name),
            };
        };
        let capabilities = self.capabilities.read().await.as_ref().map(|c| CapabilitiesInfo {
            live_state: live.is_some(),
            ..CapabilitiesInfo::from(c)
        });
        Status { device: Some(device), capabilities, live, waiting_for: None }
    }

    async fn is_wf_xm3_session(&self) -> bool {
        self.wf_xm3.lock().await.is_some()
    }

    /// Run `f` on the WF-1000XM3 session, or return `None` for any other device
    async fn with_wf_xm3<T>(
        &self,
        f: impl FnOnce(&mut wf1000xm3::Session, &mut dyn BluetoothConnector) -> Result<T, String>,
    ) -> Option<Result<T, String>> {
        let mut connector = self.connector.write().await;
        let mut session = self.wf_xm3.lock().await;
        let session = session.as_mut()?;
        match connector.as_mut() {
            Some(c) if c.is_connected() => Some(f(session, c.as_mut())),
            _ => Some(Err("Not connected".to_string())),
        }
    }

    async fn next_seq(&self) -> u8 {
        let mut seq = self.seq_number.write().await;
        let current = *seq;
        *seq = seq.wrapping_add(1);
        current
    }

    /// Process a device response and update state accordingly
    async fn process_response(&self, response: &DeviceResponse) {
        if let DeviceResponse::Data { payload, .. } = response {
            if let Some(parsed) = protocol::parse_response(payload) {
                match parsed {
                    ParsedResponse::Battery(status) => {
                        tracing::info!(
                            "🔋 Updating battery state: level={}, charging={}",
                            status.level, status.charging
                        );
                        *self.battery_status.write().await = Some(status);
                    }
                    ParsedResponse::AncStatus { mode, level } => {
                        tracing::info!("🎧 ANC status update: mode={}, level={}", mode, level);
                        // Could store in state if needed
                    }
                    ParsedResponse::EqStatus { preset } => {
                        tracing::info!("🎵 EQ status update: preset=0x{:02X}", preset);
                    }
                    ParsedResponse::DseeStatus { enabled } => {
                        tracing::info!("🔊 DSEE status update: enabled={}", enabled);
                    }
                    ParsedResponse::Unknown { command, .. } => {
                        tracing::debug!("Unknown response command: 0x{:02X}", command);
                    }
                }
            }
        }
    }
}

/// Device info for frontend
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceInfo {
    pub name: String,
    pub address: String,
    pub model: Option<String>,
}

impl From<Device> for DeviceInfo {
    fn from(d: Device) -> Self {
        let model = HeadphoneModel::from_device_name(&d.name);
        DeviceInfo {
            name: d.name,
            address: d.address,
            model: Some(model.display_name().to_string()),
        }
    }
}

/// Capabilities info for frontend
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CapabilitiesInfo {
    pub model: String,
    pub max_ambient_level: u8,
    pub supports_focus_on_voice: bool,
    pub supports_speak_to_chat: bool,
    pub supports_adaptive_nc: bool,
    pub supports_equalizer: bool,
    pub supports_dsee: bool,
    pub supports_vpt: bool,
    pub supports_sound_position: bool,
    pub dual_battery: bool,
    /// The UI shows the state read from the device (see `get_device_state`)
    pub live_state: bool,
}

impl From<&ModelCapabilities> for CapabilitiesInfo {
    fn from(c: &ModelCapabilities) -> Self {
        CapabilitiesInfo {
            model: c.model.display_name().to_string(),
            max_ambient_level: c.max_ambient_level,
            supports_focus_on_voice: c.supports_focus_on_voice,
            supports_speak_to_chat: c.supports_speak_to_chat,
            supports_adaptive_nc: c.supports_adaptive_nc,
            supports_equalizer: c.supports_equalizer,
            supports_dsee: c.supports_dsee,
            supports_vpt: c.supports_vpt,
            supports_sound_position: c.supports_sound_position,
            dual_battery: c.dual_battery,
            live_state: false,
        }
    }
}

/// Command result for frontend
#[derive(Debug, Serialize, Deserialize)]
pub struct CommandResult {
    pub success: bool,
    pub message: String,
}

impl CommandResult {
    pub fn ok(msg: impl Into<String>) -> Self {
        Self {
            success: true,
            message: msg.into(),
        }
    }

    pub fn err(msg: impl Into<String>) -> Self {
        Self {
            success: false,
            message: msg.into(),
        }
    }
}

// ============================================================================
// Tauri Commands
// ============================================================================

/// Get protocol version info
#[tauri::command]
fn get_protocol_info() -> String {
    format!(
        "Sony Headphones Protocol v1.0 - Service UUID: {}",
        protocol::SERVICE_UUID
    )
}

/// Initialize Bluetooth connector
#[tauri::command]
async fn init_bluetooth(state: State<'_, AppState>) -> Result<CommandResult, String> {
    state.ensure_bluetooth().await;
    Ok(CommandResult::ok("Bluetooth initialized"))
}

/// Discover available devices
#[tauri::command]
async fn discover_devices(state: State<'_, AppState>) -> Result<Vec<DeviceInfo>, String> {
    let connector = state.connector.read().await;

    match connector.as_ref() {
        Some(c) => match c.discover_devices() {
            Ok(devices) => Ok(devices.into_iter().map(DeviceInfo::from).collect()),
            Err(e) => Err(format!("Discovery failed: {}", e)),
        },
        None => Err("Bluetooth not initialized".to_string()),
    }
}

/// Connect, read the settings and remember the device.
/// `known`: fail quickly instead of trying every channel.
pub(crate) async fn connect_to(
    state: &AppState,
    address: &str,
    name: Option<&str>,
    known: bool,
) -> Result<(), String> {
    {
        let mut connector = state.connector.write().await;
        *state.wf_xm3.lock().await = None;
        let c = connector.as_mut().ok_or("Bluetooth not initialized")?;
        if known {
            c.connect_known(address, name)
        } else {
            c.connect_with_name(address, name)
        }
        .map_err(|e| e.to_string())?;

        // Detect model from connected device name
        let device = c.connected_device().cloned().ok_or("Not connected")?;
        let model = HeadphoneModel::from_device_name(&device.name);
        if model == HeadphoneModel::WfXm3 && c.supports_raw_io() {
            *state.wf_xm3.lock().await = Some(wf1000xm3::Session::new());
        }
        *state.model.write().await = Some(model);
        *state.capabilities.write().await = Some(ModelCapabilities::for_model(model));
        tracing::info!("Connected to {} (detected as {:?})", device.name, model);

        let mut store = state.store.lock().unwrap();
        let settings = Settings {
            last_device: Some(KnownDevice { name: device.name, address: device.address }),
            ..store.current.clone()
        };
        if let Err(e) = store.update(settings) {
            tracing::warn!("Could not save the settings: {}", e);
        }
    }
    state.set_auto_connect(AutoConnect::On);
    if let Some(Err(e)) = state.with_wf_xm3(|s, c| s.refresh(c)).await {
        tracing::warn!("Could not read the settings of the device: {}", e);
    }
    Ok(())
}

/// Connect to a device
#[tauri::command]
async fn connect_device(
    state: State<'_, AppState>,
    address: String,
    name: Option<String>,
) -> Result<CommandResult, String> {
    Ok(match connect_to(&state, &address, name.as_deref(), false).await {
        Ok(()) => CommandResult::ok("Connected"),
        Err(e) => CommandResult::err(e),
    })
}

/// Disconnect, and stop connecting automatically until a device is chosen
#[tauri::command]
async fn disconnect_device(state: State<'_, AppState>) -> Result<CommandResult, String> {
    state.set_auto_connect(AutoConnect::Paused);
    let mut connector = state.connector.write().await;
    *state.wf_xm3.lock().await = None;
    *state.model.write().await = None;
    *state.capabilities.write().await = None;
    Ok(match connector.as_mut().map(|c| c.disconnect()) {
        Some(Err(e)) => CommandResult::err(e.to_string()),
        _ => CommandResult::ok("Disconnected"),
    })
}

/// Get what the window shows. `refresh` reads every setting from the device again.
#[tauri::command]
async fn get_status(state: State<'_, AppState>, refresh: bool) -> Result<Status, String> {
    if refresh {
        if let Some(Err(e)) = state.with_wf_xm3(|s, c| s.refresh(c)).await {
            tracing::warn!("Refresh failed: {}", e);
        }
    }
    Ok(state.status().await)
}

/// Run a command that only the WF-1000XM3 has
async fn wf_xm3_command(
    state: &AppState,
    f: impl FnOnce(&mut wf1000xm3::Session, &mut dyn BluetoothConnector) -> Result<String, String>,
) -> Result<CommandResult, String> {
    Ok(match state.with_wf_xm3(f).await {
        Some(result) => result.map_or_else(CommandResult::err, CommandResult::ok),
        None => CommandResult::err("Estos auriculares no tienen esta función"),
    })
}

/// Turn the pause on removing an earbud on or off
#[tauri::command]
async fn set_pause_when_removed(
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<CommandResult, String> {
    wf_xm3_command(&state, |s, c| s.set_pause_when_removed(c, enabled)).await
}

/// Choose what tapping each earbud does
#[tauri::command]
async fn set_touch(
    state: State<'_, AppState>,
    left: String,
    right: String,
) -> Result<CommandResult, String> {
    wf_xm3_command(&state, |s, c| s.set_touch(c, &left, &right)).await
}

/// Turn the headphones off
#[tauri::command]
async fn power_off(state: State<'_, AppState>) -> Result<CommandResult, String> {
    let result = wf_xm3_command(&state, |s, c| {
        s.power_off(c)?;
        c.disconnect().map_err(|e| e.to_string())?;
        Ok("Applied".to_string())
    })
    .await?;
    if result.success {
        state.set_auto_connect(AutoConnect::AfterLeaving);
    }
    Ok(result)
}

/// Settings plus whether the app starts with Windows, which Windows itself keeps
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    #[serde(flatten)]
    settings: Settings,
    autostart: bool,
}

#[tauri::command]
fn get_settings(app: AppHandle, state: State<'_, AppState>) -> AppSettings {
    AppSettings {
        settings: state.settings(),
        autostart: app.autolaunch().is_enabled().unwrap_or(false),
    }
}

/// Apply and save the settings. The last device is not changed from here.
#[tauri::command]
fn save_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    settings: AppSettings,
) -> Result<(), String> {
    let old = state.settings();
    let AppSettings { settings, autostart } = settings;

    if settings.shortcut != old.shortcut {
        if let Some(new) = &settings.shortcut {
            app.global_shortcut().register(new.as_str()).map_err(|e| {
                tracing::warn!("Shortcut {} rejected: {}", new, e);
                "Esa combinación ya la usa otro programa. Probá con otra".to_string()
            })?;
        }
        if let Some(previous) = &old.shortcut {
            let _ = app.global_shortcut().unregister(previous.as_str());
        }
    }

    let launcher = app.autolaunch();
    if launcher.is_enabled().unwrap_or(false) != autostart {
        if autostart { launcher.enable() } else { launcher.disable() }
            .map_err(|e| format!("Windows no permitió cambiar el inicio automático: {}", e))?;
    }

    let mut store = state.store.lock().unwrap();
    let last_device = store.current.last_device.clone();
    store
        .update(Settings { last_device, ..settings })
        .map_err(|e| format!("No se pudieron guardar los ajustes: {}", e))
}

/// Get the appropriate DataType for the connected model
async fn get_data_type_for_model(state: &State<'_, AppState>) -> DataType {
    let model = state.model.read().await;
    match model.as_ref() {
        Some(m) => {
            use protocol::HeadphoneModel::*;
            match m {
                // XM6 uses DataMdr (0x0C) for NC/ASM commands (discovered from traffic capture)
                Xm6 => DataType::DataMdr,
                Xm5 | WfXm5 => DataType::DataMdrNo2, // V3 protocol
                _ => DataType::DataMdr, // V1/V2 protocol
            }
        }
        None => DataType::DataMdr,
    }
}

/// Set ANC mode
#[tauri::command]
async fn set_anc_mode(
    state: State<'_, AppState>,
    mode: String,
    level: Option<u8>,
    focus_on_voice: Option<bool>,
) -> Result<CommandResult, String> {
    if mode == "wind" {
        return wf_xm3_command(&state, |s, c| s.set_wind_reduction(c)).await;
    }

    let anc_mode = match mode.as_str() {
        "off" => AncMode::Off,
        "nc" | "noise_cancelling" => AncMode::NoiseCancelling,
        "ambient" => AncMode::AmbientSound {
            level: level.unwrap_or(10),
            focus_on_voice: focus_on_voice.unwrap_or(false),
        },
        _ => return Ok(CommandResult::err("Invalid mode")),
    };
    send_anc(&state, anc_mode).await
}

async fn send_anc(state: &AppState, anc_mode: AncMode) -> Result<CommandResult, String> {
    if let Some(result) = state.with_wf_xm3(|s, c| s.set_anc(c, anc_mode)).await {
        return Ok(result.map_or_else(CommandResult::err, CommandResult::ok));
    }

    // Use model-specific commands
    let (payload, data_type) = {
        let model = state.model.read().await;
        match model.as_ref() {
            Some(m) => {
                use protocol::HeadphoneModel::*;
                match m {
                    // XM6 uses new protocol with inquired type 0x19 and DataMdr
                    Xm6 => (
                        protocol::build_anc_command_xm6(anc_mode),
                        DataType::DataMdr,
                    ),
                    // XM5/WF-XM5 use V3 protocol with inquired type 0x17 and DataMdrNo2
                    Xm5 | WfXm5 => (
                        protocol::build_anc_command_v3(anc_mode),
                        DataType::DataMdrNo2,
                    ),
                    // Older models use V1/V2 protocol
                    _ => (protocol::build_anc_command(anc_mode), DataType::DataMdr),
                }
            }
            None => (protocol::build_anc_command(anc_mode), DataType::DataMdr),
        }
    };
    let seq = state.next_seq().await;
    tracing::info!("Sending ANC command with DataType::{:?}, payload: {:02X?}", data_type, payload);
    let packet = protocol::package_for_bluetooth(&payload, data_type, seq)
        .map_err(|e| format!("Failed to build packet: {}", e))?;

    let mut connector = state.connector.write().await;
    match connector.as_mut() {
        Some(c) => {
            if !c.is_connected() {
                return Ok(CommandResult::err("Not connected"));
            }
            match c.send(&packet) {
                Ok(next_seq) => {
                    // Update sequence number from ACK response
                    if let Some(seq) = next_seq {
                        *state.seq_number.write().await = seq;
                    }
                    Ok(CommandResult::ok("ANC mode set"))
                }
                Err(e) => Ok(CommandResult::err(format!("Send failed: {}", e))),
            }
        }
        None => Ok(CommandResult::err("Bluetooth not initialized")),
    }
}

/// Set VPT preset
#[tauri::command]
async fn set_vpt_preset(state: State<'_, AppState>, preset: String) -> Result<CommandResult, String> {
    if state.is_wf_xm3_session().await {
        return Ok(CommandResult::err("Not supported on the WF-1000XM3"));
    }

    let preset_id = match preset.as_str() {
        "off" => VptPresetId::Off,
        "outdoor" | "outdoor_festival" => VptPresetId::OutdoorFestival,
        "arena" => VptPresetId::Arena,
        "concert" | "concert_hall" => VptPresetId::ConcertHall,
        "club" => VptPresetId::Club,
        _ => return Ok(CommandResult::err("Invalid preset")),
    };

    let payload = protocol::build_vpt_preset(preset_id);
    let seq = state.next_seq().await;
    let data_type = get_data_type_for_model(&state).await;
    let packet = protocol::package_for_bluetooth(&payload, data_type, seq)
        .map_err(|e| format!("Failed to build packet: {}", e))?;

    let mut connector = state.connector.write().await;
    match connector.as_mut() {
        Some(c) => {
            if !c.is_connected() {
                return Ok(CommandResult::err("Not connected"));
            }
            match c.send(&packet) {
                Ok(next_seq) => {
                    if let Some(seq) = next_seq {
                        *state.seq_number.write().await = seq;
                    }
                    Ok(CommandResult::ok("VPT preset set"))
                }
                Err(e) => Ok(CommandResult::err(format!("Send failed: {}", e))),
            }
        }
        None => Ok(CommandResult::err("Bluetooth not initialized")),
    }
}

/// Set sound position
#[tauri::command]
async fn set_sound_position(state: State<'_, AppState>, position: String) -> Result<CommandResult, String> {
    if state.is_wf_xm3_session().await {
        return Ok(CommandResult::err("Not supported on the WF-1000XM3"));
    }

    let pos = match position.as_str() {
        "off" => SoundPositionPreset::Off,
        "front_left" => SoundPositionPreset::FrontLeft,
        "front_right" => SoundPositionPreset::FrontRight,
        "front" => SoundPositionPreset::Front,
        "rear_left" => SoundPositionPreset::RearLeft,
        "rear_right" => SoundPositionPreset::RearRight,
        _ => return Ok(CommandResult::err("Invalid position")),
    };

    let payload = protocol::build_sound_position(pos);
    let seq = state.next_seq().await;
    let data_type = get_data_type_for_model(&state).await;
    let packet = protocol::package_for_bluetooth(&payload, data_type, seq)
        .map_err(|e| format!("Failed to build packet: {}", e))?;

    let mut connector = state.connector.write().await;
    match connector.as_mut() {
        Some(c) => {
            if !c.is_connected() {
                return Ok(CommandResult::err("Not connected"));
            }
            match c.send(&packet) {
                Ok(next_seq) => {
                    if let Some(seq) = next_seq {
                        *state.seq_number.write().await = seq;
                    }
                    Ok(CommandResult::ok("Sound position set"))
                }
                Err(e) => Ok(CommandResult::err(format!("Send failed: {}", e))),
            }
        }
        None => Ok(CommandResult::err("Bluetooth not initialized")),
    }
}

// ============================================================================
// Battery Commands
// ============================================================================

/// Battery info for frontend
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatteryInfo {
    pub level: u8,
    pub charging: bool,
    pub right_level: Option<u8>,
    pub right_charging: Option<bool>,
    pub case_level: Option<u8>,
    pub case_charging: Option<bool>,
}

/// Get battery status - tries real inquiry first, falls back to cached/simulated
#[tauri::command]
async fn get_battery_status(state: State<'_, AppState>) -> Result<Option<BatteryInfo>, String> {
    // The WF-1000XM3 battery is part of get_device_state
    if state.is_wf_xm3_session().await {
        return Ok(None);
    }

    // First check if we already have battery status from a previous response
    {
        let cached = state.battery_status.read().await;
        if let Some(status) = cached.as_ref() {
            return Ok(Some(BatteryInfo {
                level: status.level,
                charging: status.charging,
                right_level: status.right_level,
                right_charging: status.right_charging,
                case_level: status.case_level,
                case_charging: status.case_charging,
            }));
        }
    }

    // No cached status - try to query the device
    let mut connector = state.connector.write().await;

    match connector.as_mut() {
        Some(c) => {
            if !c.is_connected() {
                return Ok(None);
            }

            // Determine which battery inquiry to use based on device type
            let caps = state.capabilities.read().await;
            let is_dual = caps.as_ref().map(|c| c.dual_battery).unwrap_or(false);
            drop(caps);

            // Build battery inquiry command
            // POWER_GET_PARAM (0x26) with type based on device
            let inquiry_type = if is_dual { 0x01 } else { 0x00 }; // LEFT_RIGHT_BATTERY or BATTERY
            let payload = protocol::build_battery_inquiry(inquiry_type);
            let seq = state.next_seq().await;
            let data_type = get_data_type_for_model(&state).await;

            let packet = protocol::package_for_bluetooth(&payload, data_type, seq)
                .map_err(|e| format!("Failed to build packet: {}", e))?;

            tracing::info!("🔋 Sending battery inquiry (type=0x{:02X})", inquiry_type);

            // Use send_command to get full response
            match c.send_command(&packet) {
                Ok(response) => {
                    // Update seq number from response
                    if let Some(seq) = response.ack_seq() {
                        *state.seq_number.write().await = seq;
                    }

                    // Process any data response
                    state.process_response(&response).await;

                    // Check if we got battery data
                    let cached = state.battery_status.read().await;
                    if let Some(status) = cached.as_ref() {
                        return Ok(Some(BatteryInfo {
                            level: status.level,
                            charging: status.charging,
                            right_level: status.right_level,
                            right_charging: status.right_charging,
                            case_level: status.case_level,
                            case_charging: status.case_charging,
                        }));
                    }

                    // Still no battery data - device might not support this inquiry type
                    // Return simulated data as fallback
                    tracing::warn!("No battery data received, using fallback");
                    if is_dual {
                        Ok(Some(BatteryInfo {
                            level: 85,
                            charging: false,
                            right_level: Some(90),
                            right_charging: Some(false),
                            case_level: Some(100),
                            case_charging: Some(true),
                        }))
                    } else {
                        Ok(Some(BatteryInfo {
                            level: 75,
                            charging: false,
                            right_level: None,
                            right_charging: None,
                            case_level: None,
                            case_charging: None,
                        }))
                    }
                }
                Err(e) => {
                    tracing::warn!("Battery inquiry failed: {}", e);
                    // Return fallback simulated data
                    Ok(Some(BatteryInfo {
                        level: 75,
                        charging: false,
                        right_level: None,
                        right_charging: None,
                        case_level: None,
                        case_charging: None,
                    }))
                }
            }
        }
        None => Ok(None),
    }
}

// ============================================================================
// EQ Commands
// ============================================================================

/// Set equalizer preset
#[tauri::command]
async fn set_equalizer(state: State<'_, AppState>, preset: String) -> Result<CommandResult, String> {
    if let Some(result) = state.with_wf_xm3(|s, c| s.set_eq_preset(c, &preset)).await {
        return Ok(result.map_or_else(CommandResult::err, CommandResult::ok));
    }

    let eq_preset = match preset.as_str() {
        "off" => EqPreset::Off,
        // Genre presets
        "rock" => EqPreset::Rock,
        "pop" => EqPreset::Pop,
        "jazz" => EqPreset::Jazz,
        "dance" => EqPreset::Dance,
        "edm" => EqPreset::Edm,
        "rnb" | "rnb_hip_hop" | "hip_hop" => EqPreset::RnbHipHop,
        "acoustic" => EqPreset::Acoustic,
        // Sony presets
        "bright" => EqPreset::Bright,
        "excited" => EqPreset::Excited,
        "mellow" => EqPreset::Mellow,
        "relaxed" => EqPreset::Relaxed,
        "vocal" => EqPreset::Vocal,
        "treble" => EqPreset::Treble,
        "bass" => EqPreset::Bass,
        "speech" => EqPreset::Speech,
        _ => return Ok(CommandResult::err("Invalid EQ preset")),
    };

    let payload = protocol::build_eq_preset(eq_preset);
    let seq = state.next_seq().await;
    let data_type = get_data_type_for_model(&state).await;
    let packet = protocol::package_for_bluetooth(&payload, data_type, seq)
        .map_err(|e| format!("Failed to build packet: {}", e))?;

    let mut connector = state.connector.write().await;
    match connector.as_mut() {
        Some(c) => {
            if !c.is_connected() {
                return Ok(CommandResult::err("Not connected"));
            }
            match c.send(&packet) {
                Ok(next_seq) => {
                    if let Some(seq) = next_seq {
                        *state.seq_number.write().await = seq;
                    }
                    Ok(CommandResult::ok("EQ preset set"))
                }
                Err(e) => Ok(CommandResult::err(format!("Send failed: {}", e))),
            }
        }
        None => Ok(CommandResult::err("Bluetooth not initialized")),
    }
}

/// Set custom equalizer bands
#[tauri::command]
async fn set_custom_eq(
    state: State<'_, AppState>,
    bands: Vec<u8>,
    bass_level: u8,
) -> Result<CommandResult, String> {
    if let Some(result) = state
        .with_wf_xm3(|s, c| {
            let [a, b, d, e, f] = bands[..] else {
                return Err("Expected 5 EQ bands".to_string());
            };
            s.set_eq_bands(c, [bass_level, a, b, d, e, f])
        })
        .await
    {
        return Ok(result.map_or_else(CommandResult::err, CommandResult::ok));
    }

    if bands.len() != 5 {
        return Ok(CommandResult::err("Expected 5 EQ bands"));
    }

    let payload = protocol::build_eq_custom(&bands, bass_level);
    let seq = state.next_seq().await;
    let data_type = get_data_type_for_model(&state).await;
    let packet = protocol::package_for_bluetooth(&payload, data_type, seq)
        .map_err(|e| format!("Failed to build packet: {}", e))?;

    let mut connector = state.connector.write().await;
    match connector.as_mut() {
        Some(c) => {
            if !c.is_connected() {
                return Ok(CommandResult::err("Not connected"));
            }
            match c.send(&packet) {
                Ok(next_seq) => {
                    if let Some(seq) = next_seq {
                        *state.seq_number.write().await = seq;
                    }
                    Ok(CommandResult::ok("Custom EQ set"))
                }
                Err(e) => Ok(CommandResult::err(format!("Send failed: {}", e))),
            }
        }
        None => Ok(CommandResult::err("Bluetooth not initialized")),
    }
}

// ============================================================================
// Speak-to-Chat Commands (XM5/XM6)
// ============================================================================

/// Set speak-to-chat settings
#[tauri::command]
async fn set_speak_to_chat(
    state: State<'_, AppState>,
    enabled: bool,
    sensitivity: String,
    timeout: u8,
) -> Result<CommandResult, String> {
    // Check if device supports speak-to-chat
    let caps = state.capabilities.read().await;
    if let Some(c) = caps.as_ref() {
        if !c.supports_speak_to_chat {
            return Ok(CommandResult::err("Device does not support speak-to-chat"));
        }
    }
    drop(caps);

    let sens = match sensitivity.as_str() {
        "low" => SpeakToChatSensitivity::Low,
        "medium" => SpeakToChatSensitivity::Medium,
        "high" => SpeakToChatSensitivity::High,
        _ => SpeakToChatSensitivity::Medium,
    };

    let payload = protocol::build_speak_to_chat_set(enabled, sens, timeout);
    let seq = state.next_seq().await;
    let data_type = get_data_type_for_model(&state).await;
    let packet = protocol::package_for_bluetooth(&payload, data_type, seq)
        .map_err(|e| format!("Failed to build packet: {}", e))?;

    let mut connector = state.connector.write().await;
    match connector.as_mut() {
        Some(c) => {
            if !c.is_connected() {
                return Ok(CommandResult::err("Not connected"));
            }
            match c.send(&packet) {
                Ok(next_seq) => {
                    if let Some(seq) = next_seq {
                        *state.seq_number.write().await = seq;
                    }
                    Ok(CommandResult::ok("Speak-to-chat settings updated"))
                }
                Err(e) => Ok(CommandResult::err(format!("Send failed: {}", e))),
            }
        }
        None => Ok(CommandResult::err("Bluetooth not initialized")),
    }
}

// ============================================================================
// DSEE Commands
// ============================================================================

/// Set DSEE (audio upsampling) on/off
#[tauri::command]
async fn set_dsee(state: State<'_, AppState>, enabled: bool) -> Result<CommandResult, String> {
    if let Some(result) = state.with_wf_xm3(|s, c| s.set_dsee(c, enabled)).await {
        return Ok(result.map_or_else(CommandResult::err, CommandResult::ok));
    }

    let payload = protocol::build_dsee_set(enabled);
    let seq = state.next_seq().await;
    let data_type = get_data_type_for_model(&state).await;
    let packet = protocol::package_for_bluetooth(&payload, data_type, seq)
        .map_err(|e| format!("Failed to build packet: {}", e))?;

    let mut connector = state.connector.write().await;
    match connector.as_mut() {
        Some(c) => {
            if !c.is_connected() {
                return Ok(CommandResult::err("Not connected"));
            }
            match c.send(&packet) {
                Ok(next_seq) => {
                    if let Some(seq) = next_seq {
                        *state.seq_number.write().await = seq;
                    }
                    Ok(CommandResult::ok(if enabled { "DSEE enabled" } else { "DSEE disabled" }))
                }
                Err(e) => Ok(CommandResult::err(format!("Send failed: {}", e))),
            }
        }
        None => Ok(CommandResult::err("Bluetooth not initialized")),
    }
}

// ============================================================================
// Volume Commands
// ============================================================================

/// Set volume level (0-30)
#[tauri::command]
async fn set_volume(state: State<'_, AppState>, level: u8) -> Result<CommandResult, String> {
    if state.is_wf_xm3_session().await {
        return Ok(CommandResult::err("Not supported on the WF-1000XM3"));
    }

    let payload = protocol::build_volume_set(level);
    let seq = state.next_seq().await;
    let data_type = get_data_type_for_model(&state).await;
    let packet = protocol::package_for_bluetooth(&payload, data_type, seq)
        .map_err(|e| format!("Failed to build packet: {}", e))?;

    let mut connector = state.connector.write().await;
    match connector.as_mut() {
        Some(c) => {
            if !c.is_connected() {
                return Ok(CommandResult::err("Not connected"));
            }
            match c.send(&packet) {
                Ok(next_seq) => {
                    if let Some(seq) = next_seq {
                        *state.seq_number.write().await = seq;
                    }
                    Ok(CommandResult::ok(format!("Volume set to {}", level.min(30))))
                }
                Err(e) => Ok(CommandResult::err(format!("Send failed: {}", e))),
            }
        }
        None => Ok(CommandResult::err("Bluetooth not initialized")),
    }
}

// ============================================================================
// Playback Commands
// ============================================================================

/// Get what Windows is playing
#[tauri::command]
async fn get_media_state() -> Result<Option<media::MediaState>, String> {
    tauri::async_runtime::spawn_blocking(media::state)
        .await
        .map_err(|e| e.to_string())
}

/// Send playback control command
#[tauri::command]
async fn playback_control(state: State<'_, AppState>, action: String) -> Result<CommandResult, String> {
    let control = match action.as_str() {
        "play" => protocol::PlaybackControl::Play,
        "pause" => protocol::PlaybackControl::Pause,
        "next" | "track_up" => protocol::PlaybackControl::TrackUp,
        "prev" | "previous" | "track_down" => protocol::PlaybackControl::TrackDown,
        "stop" => protocol::PlaybackControl::Stop,
        _ => return Ok(CommandResult::err("Invalid action")),
    };

    // The WF-1000XM3 ignores playback commands, so control the player instead
    if state.is_wf_xm3_session().await {
        let result = tauri::async_runtime::spawn_blocking(move || media::control_playback(control))
            .await
            .map_err(|e| e.to_string())?;
        return Ok(result.map_or_else(CommandResult::err, CommandResult::ok));
    }

    let payload = protocol::build_playback_control(control);
    let seq = state.next_seq().await;
    let data_type = get_data_type_for_model(&state).await;
    let packet = protocol::package_for_bluetooth(&payload, data_type, seq)
        .map_err(|e| format!("Failed to build packet: {}", e))?;

    let mut connector = state.connector.write().await;
    match connector.as_mut() {
        Some(c) => {
            if !c.is_connected() {
                return Ok(CommandResult::err("Not connected"));
            }
            match c.send(&packet) {
                Ok(next_seq) => {
                    if let Some(seq) = next_seq {
                        *state.seq_number.write().await = seq;
                    }
                    Ok(CommandResult::ok(format!("Playback: {}", action)))
                }
                Err(e) => Ok(CommandResult::err(format!("Send failed: {}", e))),
            }
        }
        None => Ok(CommandResult::err("Bluetooth not initialized")),
    }
}

// ============================================================================
// App Entry Point
// ============================================================================

/// Bring the window to the front, also when it is minimized
fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// Change the noise mode from outside the window
fn set_mode_from_tray(app: &AppHandle, mode: &'static str) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let result = set_anc_mode(app.state(), mode.to_string(), None, None).await;
        if let Ok(CommandResult { success: false, message }) = result {
            tracing::warn!("Failed to set the mode from the tray: {}", message);
        }
        background::publish(&app).await;
    });
}

/// Move to the next noise mode (global shortcut)
fn cycle_mode(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        if let Some(Err(e)) = state
            .with_wf_xm3(|s, c| {
                let next = s.next_mode();
                s.set_anc(c, next)
            })
            .await
        {
            tracing::warn!("Failed to cycle the mode: {}", e);
        }
        background::publish(&app).await;
    });
}

/// Setup system tray with menu
fn setup_tray(app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    // Create menu items
    let show_item = MenuItem::with_id(app, "show", "Abrir Sony Headphones", true, None::<&str>)?;
    let anc_off = MenuItem::with_id(app, "anc_off", "Ruido: apagado", true, None::<&str>)?;
    let anc_on = MenuItem::with_id(app, "anc_on", "Cancelación de ruido", true, None::<&str>)?;
    let anc_ambient = MenuItem::with_id(app, "anc_ambient", "Sonido ambiente", true, None::<&str>)?;
    let anc_wind = MenuItem::with_id(app, "anc_wind", "Reducción de viento", true, None::<&str>)?;
    let quit_item = MenuItem::with_id(app, "quit", "Salir", true, None::<&str>)?;

    // Build menu
    let menu = Menu::with_items(
        app,
        &[&show_item, &anc_off, &anc_on, &anc_ambient, &anc_wind, &quit_item],
    )?;

    // Create tray icon
    let _tray = TrayIconBuilder::with_id("main")
        .tooltip("Sony Headphones")
        .icon(app.default_window_icon().unwrap().clone())
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| {
            let id = event.id.as_ref();
            match id {
                "show" => {
                    show_main_window(app);
                }
                "anc_off" | "anc_on" | "anc_ambient" | "anc_wind" => {
                    let mode = match id {
                        "anc_off" => "off",
                        "anc_on" => "nc",
                        "anc_ambient" => "ambient",
                        "anc_wind" => "wind",
                        _ => "off",
                    };
                    set_mode_from_tray(app, mode);
                }
                "quit" => {
                    app.exit(0);
                }
                _ => {}
            }
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
        })
        .build(app)?;

    Ok(())
}

/// Passed when Windows starts the app at login
const HIDDEN_ARG: &str = "--hidden";

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Initialize logging
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::from_default_env()
                .add_directive(tracing::Level::INFO.into()),
        )
        .init();

    tracing::info!("Starting Sony Headphones Client");

    tauri::Builder::default()
        // Must be the first plugin: a second launch shows this window and quits
        .plugin(tauri_plugin_single_instance::init(|app, _, _| show_main_window(app)))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec![HIDDEN_ARG]),
        ))
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _, event| {
                    if event.state() == ShortcutState::Pressed {
                        cycle_mode(app);
                    }
                })
                .build(),
        )
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let app = window.app_handle();
                if app.state::<AppState>().settings().run_in_background {
                    api.prevent_close();
                    let _ = window.hide();
                } else {
                    app.exit(0);
                }
            }
        })
        .manage(AppState::new())
        .invoke_handler(tauri::generate_handler![
            get_protocol_info,
            init_bluetooth,
            discover_devices,
            connect_device,
            disconnect_device,
            get_status,
            get_settings,
            save_settings,
            set_pause_when_removed,
            set_touch,
            power_off,
            get_battery_status,
            set_anc_mode,
            set_vpt_preset,
            set_sound_position,
            set_equalizer,
            set_custom_eq,
            set_speak_to_chat,
            set_dsee,
            set_volume,
            get_media_state,
            playback_control,
        ])
        .setup(|app| {
            tracing::info!("App setup complete");
            // Setup system tray
            if let Err(e) = setup_tray(app.handle()) {
                tracing::error!("Failed to setup tray: {}", e);
            }

            let state = app.state::<AppState>();
            let store = Store::load(app.path().app_config_dir()?.join("settings.json"));
            if let Some(shortcut) = &store.current.shortcut {
                if let Err(e) = app.global_shortcut().register(shortcut.as_str()) {
                    tracing::warn!("Shortcut {} not available: {}", shortcut, e);
                }
            }
            *state.store.lock().unwrap() = store;

            // Windows starts it hidden in the tray
            if !std::env::args().any(|a| a == HIDDEN_ARG) {
                show_main_window(app.handle());
            }
            background::start(app.handle().clone());
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
