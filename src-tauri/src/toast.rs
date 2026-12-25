//! Windows notifications.

/// `app_id` must match the Start menu shortcut the installer creates.
#[cfg(target_os = "windows")]
pub fn show(app_id: &str, title: &str, body: &str) -> Result<(), String> {
    use windows::core::{h, HSTRING};
    use windows::UI::Notifications::{
        ToastNotification, ToastNotificationManager, ToastTemplateType,
    };

    let run = || -> windows::core::Result<()> {
        let xml = ToastNotificationManager::GetTemplateContent(ToastTemplateType::ToastText02)?;
        let texts = xml.GetElementsByTagName(h!("text"))?;
        for (i, text) in [title, body].into_iter().enumerate() {
            let node = xml.CreateTextNode(&HSTRING::from(text))?;
            texts.Item(i as u32)?.AppendChild(&node)?;
        }
        let toast = ToastNotification::CreateToastNotification(&xml)?;
        ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(app_id))?.Show(&toast)
    };
    run().map_err(|e| e.message())
}

#[cfg(not(target_os = "windows"))]
pub fn show(_app_id: &str, _title: &str, _body: &str) -> Result<(), String> {
    Err("Notifications are only available on Windows".to_string())
}
