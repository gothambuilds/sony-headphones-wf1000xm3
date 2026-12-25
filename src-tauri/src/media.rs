//! Playback control through the Windows media session (the same one the media
//! keys use), for headphones that do not accept playback commands themselves.

use crate::protocol::PlaybackControl;
use serde::Serialize;

/// What the current player reports
#[derive(Debug, Clone, Serialize)]
pub struct MediaState {
    pub title: String,
    pub artist: String,
    pub playing: bool,
}

/// State of the current player, or `None` if there is none. Blocks briefly.
#[cfg(target_os = "windows")]
pub fn state() -> Option<MediaState> {
    use windows::Media::Control::GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status;

    let session = current_session().ok()?;
    let status = session.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()).ok()?;
    // Some players expose no metadata; the controls still work for them.
    let (title, artist) = session
        .TryGetMediaPropertiesAsync()
        .and_then(|r| r.get())
        .and_then(|p| Ok((p.Title()?.to_string(), p.Artist()?.to_string())))
        .unwrap_or_default();
    Some(MediaState {
        title,
        artist,
        playing: status == Status::Playing,
    })
}

#[cfg(not(target_os = "windows"))]
pub fn state() -> Option<MediaState> {
    None
}

/// Control whichever player Windows considers current. Blocks briefly.
#[cfg(target_os = "windows")]
pub fn control_playback(control: PlaybackControl) -> Result<String, String> {
    let session = current_session()?;
    let request = match control {
        PlaybackControl::Play => session.TryPlayAsync(),
        PlaybackControl::Pause => session.TryPauseAsync(),
        PlaybackControl::Stop => session.TryStopAsync(),
        PlaybackControl::TrackUp => session.TrySkipNextAsync(),
        PlaybackControl::TrackDown => session.TrySkipPreviousAsync(),
        _ => return Err("Unsupported playback action".to_string()),
    };
    match request.and_then(|r| r.get()) {
        Ok(true) => Ok("Playback command sent".to_string()),
        Ok(false) => Err("El reproductor no acepta esta acción".to_string()),
        Err(e) => Err(format!("Windows no pudo controlar el reproductor: {}", e.message())),
    }
}

#[cfg(target_os = "windows")]
const NO_PLAYER: &str = "No hay ningún reproductor abierto";

#[cfg(target_os = "windows")]
fn current_session(
) -> Result<windows::Media::Control::GlobalSystemMediaTransportControlsSession, String> {
    use windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager as Manager;

    Manager::RequestAsync()
        .and_then(|r| r.get())
        .map_err(|e| format!("El control multimedia de Windows no está disponible: {}", e.message()))?
        .GetCurrentSession()
        .map_err(|_| NO_PLAYER.to_string())
}

#[cfg(not(target_os = "windows"))]
pub fn control_playback(_control: PlaybackControl) -> Result<String, String> {
    Err("Playback control is only available on Windows".to_string())
}

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use super::*;

    /// Only looks the player up, so it never disturbs what is playing.
    #[test]
    fn media_session_lookup_works() {
        match current_session() {
            Ok(s) => {
                println!("current player found: {}", s.GetPlaybackInfo().is_ok());
                assert!(state().is_some());
            },
            Err(e) => {
                println!("{e}");
                assert_eq!(e, NO_PLAYER);
            }
        }
    }
}
