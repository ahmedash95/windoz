//! Side effects that don't involve windows: exec, volume, start-at-login.

use std::ffi::c_void;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};

use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2_foundation::NSError;
use windoz_types::VolumeAction;

use crate::ffi::{self, AudioObjectID, AudioObjectPropertyAddress};

// ---------------------------------------------------------------------------------------------
// exec
// ---------------------------------------------------------------------------------------------

/// Spawn `argv` detached (own process group, null stdio) with exactly `env`. `argv[0]` is
/// resolved via the PATH in `env`. A thread reaps the child so it never becomes a zombie.
pub fn exec(argv: &[String], env: &[(String, String)]) {
    let Some((program, args)) = argv.split_first() else {
        tracing::warn!("exec with empty argv");
        return;
    };
    let mut cmd = Command::new(program);
    cmd.args(args)
        .env_clear()
        .envs(env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    match cmd.spawn() {
        Ok(mut child) => {
            let pid = child.id();
            tracing::debug!(pid, ?argv, "exec spawned");
            let r = std::thread::Builder::new()
                .name("windoz-reaper".into())
                .spawn(move || match child.wait() {
                    Ok(status) => tracing::debug!(pid, %status, "exec finished"),
                    Err(e) => tracing::debug!(pid, "wait failed: {e}"),
                });
            if let Err(e) = r {
                tracing::warn!("failed to spawn reaper thread: {e}");
            }
        }
        Err(e) => tracing::warn!(?argv, "exec failed: {e}"),
    }
}

// ---------------------------------------------------------------------------------------------
// volume (CoreAudio, default output device)
// ---------------------------------------------------------------------------------------------

/// AeroSpace steps by 1/16 (ISSoundAdditions `increaseVolume(by: 0.0625)`).
pub const VOLUME_STEP: f32 = 0.0625;

fn addr(selector: u32, scope: u32, element: u32) -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress {
        selector,
        scope,
        element,
    }
}

fn get_u32(obj: AudioObjectID, a: AudioObjectPropertyAddress) -> Option<u32> {
    let mut v: u32 = 0;
    let mut size = std::mem::size_of::<u32>() as u32;
    // SAFETY: out buffer matches size.
    let st = unsafe {
        ffi::AudioObjectGetPropertyData(
            obj,
            &a,
            0,
            std::ptr::null(),
            &mut size,
            &mut v as *mut u32 as *mut c_void,
        )
    };
    (st == 0).then_some(v)
}

fn get_f32(obj: AudioObjectID, a: AudioObjectPropertyAddress) -> Option<f32> {
    let mut v: f32 = 0.0;
    let mut size = std::mem::size_of::<f32>() as u32;
    // SAFETY: out buffer matches size.
    let st = unsafe {
        ffi::AudioObjectGetPropertyData(
            obj,
            &a,
            0,
            std::ptr::null(),
            &mut size,
            &mut v as *mut f32 as *mut c_void,
        )
    };
    (st == 0).then_some(v)
}

fn has(obj: AudioObjectID, a: AudioObjectPropertyAddress) -> bool {
    // SAFETY: plain query.
    unsafe { ffi::AudioObjectHasProperty(obj, &a) != 0 }
}

fn set_raw<T>(obj: AudioObjectID, a: AudioObjectPropertyAddress, v: &T) -> bool {
    // SAFETY: data pointer/size describe `v`.
    let st = unsafe {
        ffi::AudioObjectSetPropertyData(
            obj,
            &a,
            0,
            std::ptr::null(),
            std::mem::size_of::<T>() as u32,
            v as *const T as *const c_void,
        )
    };
    if st != 0 {
        tracing::debug!(
            selector = a.selector,
            element = a.element,
            st,
            "AudioObjectSetPropertyData failed"
        );
    }
    st == 0
}

fn default_output_device() -> Option<AudioObjectID> {
    get_u32(
        ffi::kAudioObjectSystemObject,
        addr(
            ffi::kAudioHardwarePropertyDefaultOutputDevice,
            ffi::kAudioObjectPropertyScopeGlobal,
            ffi::kAudioObjectPropertyElementMain,
        ),
    )
    .filter(|d| *d != 0)
}

fn out_addr(selector: u32, element: u32) -> AudioObjectPropertyAddress {
    addr(selector, ffi::kAudioDevicePropertyScopeOutput, element)
}

/// Current volume 0..=1 and mute state of the default output device.
pub fn read_volume() -> Option<(f32, bool)> {
    let dev = default_output_device()?;
    let vm = out_addr(
        ffi::kAudioHardwareServiceDeviceProperty_VirtualMainVolume,
        ffi::kAudioObjectPropertyElementMain,
    );
    let volume = get_f32(dev, vm)
        .or_else(|| get_f32(dev, out_addr(ffi::kAudioDevicePropertyVolumeScalar, 0)))
        .or_else(|| {
            // Per-channel devices: average left/right.
            let l = get_f32(dev, out_addr(ffi::kAudioDevicePropertyVolumeScalar, 1))?;
            let r = get_f32(dev, out_addr(ffi::kAudioDevicePropertyVolumeScalar, 2)).unwrap_or(l);
            Some((l + r) / 2.0)
        })?;
    let muted = get_u32(dev, out_addr(ffi::kAudioDevicePropertyMute, 0)).unwrap_or(0) != 0;
    Some((volume.clamp(0.0, 1.0), muted))
}

fn write_volume(dev: AudioObjectID, v: f32) -> bool {
    let v = v.clamp(0.0, 1.0);
    let vm = out_addr(
        ffi::kAudioHardwareServiceDeviceProperty_VirtualMainVolume,
        ffi::kAudioObjectPropertyElementMain,
    );
    if has(dev, vm) && set_raw(dev, vm, &v) {
        return true;
    }
    let main = out_addr(ffi::kAudioDevicePropertyVolumeScalar, 0);
    if has(dev, main) && set_raw(dev, main, &v) {
        return true;
    }
    let mut ok = false;
    for ch in 1..=2 {
        let a = out_addr(ffi::kAudioDevicePropertyVolumeScalar, ch);
        if has(dev, a) {
            ok |= set_raw(dev, a, &v);
        }
    }
    ok
}

fn write_mute(dev: AudioObjectID, muted: bool) -> bool {
    let a = out_addr(ffi::kAudioDevicePropertyMute, 0);
    has(dev, a) && set_raw(dev, a, &u32::from(muted))
}

/// New (volume, mute) after an action; `None` volume = leave unchanged.
/// Mirrors ISSoundAdditions' `autoMuteUnmute`, which AeroSpace uses: setting a level mutes at
/// zero and unmutes otherwise.
pub fn plan_volume(action: &VolumeAction, current: f32, muted: bool) -> (Option<f32>, bool) {
    let set = |v: f32| {
        let v = v.clamp(0.0, 1.0);
        (Some(v), v <= 0.005)
    };
    match action {
        VolumeAction::Up => set(current + VOLUME_STEP),
        VolumeAction::Down => set(current - VOLUME_STEP),
        VolumeAction::Set(n) => set(f32::from((*n).min(100)) / 100.0),
        VolumeAction::MuteToggle => (None, !muted),
        VolumeAction::MuteOn => (None, true),
        VolumeAction::MuteOff => (None, false),
    }
}

pub fn apply_volume(action: &VolumeAction) {
    let Some(dev) = default_output_device() else {
        tracing::warn!("volume: no default output device");
        return;
    };
    let (current, muted) = read_volume().unwrap_or((0.0, false));
    let (volume, mute) = plan_volume(action, current, muted);
    if let Some(v) = volume {
        if !write_volume(dev, v) {
            tracing::warn!("volume: device does not accept volume changes");
        }
    }
    if mute != muted && !write_mute(dev, mute) {
        tracing::warn!("volume: device does not support mute");
    }
}

// ---------------------------------------------------------------------------------------------
// start at login (SMAppService.mainApp, macOS 13+)
// ---------------------------------------------------------------------------------------------

fn main_app_service() -> Option<Retained<AnyObject>> {
    let Some(cls) = AnyClass::get(c"SMAppService") else {
        tracing::warn!("start-at-login: SMAppService unavailable");
        return None;
    };
    // SAFETY: +[SMAppService mainAppService] returns an autoreleased SMAppService.
    let service: Option<Retained<AnyObject>> = unsafe { msg_send![cls, mainAppService] };
    if service.is_none() {
        tracing::warn!("start-at-login: no main app service");
    }
    service
}

/// SMAppServiceStatus: 0 notRegistered, 1 enabled, 2 requiresApproval, 3 notFound.
fn service_status(service: &AnyObject) -> isize {
    // SAFETY: -[SMAppService status] returns an NSInteger enum.
    unsafe { msg_send![service, status] }
}

/// Whether windoz is registered to launch at login (System Settings → General → Login Items).
pub fn start_at_login_enabled() -> bool {
    main_app_service().is_some_and(|s| service_status(&s) == 1)
}

pub fn set_start_at_login(enabled: bool) {
    let Some(service) = main_app_service() else {
        return;
    };
    let status = service_status(&service);
    // Registering twice is harmless but unregistering something never registered fails with
    // "Operation not permitted", so only act on a real change.
    if enabled == (status == 1) {
        return;
    }
    if !enabled && status != 1 && status != 2 {
        return;
    }
    let mut err: *mut NSError = std::ptr::null_mut();
    // SAFETY: -registerAndReturnError: / -unregisterAndReturnError: take an NSError** out param.
    let ok: bool = unsafe {
        if enabled {
            msg_send![&*service, registerAndReturnError: &mut err]
        } else {
            msg_send![&*service, unregisterAndReturnError: &mut err]
        }
    };
    if ok {
        tracing::info!(enabled, "start-at-login updated");
    } else {
        // SAFETY: on failure err is either null or an autoreleased NSError.
        let msg = unsafe { err.as_ref() }
            .map(|e| e.localizedDescription().to_string())
            .unwrap_or_else(|| "unknown error".into());
        // Expected when not running from an .app bundle.
        tracing::warn!(enabled, "start-at-login failed: {msg}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn up_steps_by_a_sixteenth_and_unmutes() {
        let (v, m) = plan_volume(&VolumeAction::Up, 0.5, true);
        assert_eq!(v, Some(0.5625));
        assert!(!m);
    }

    #[test]
    fn down_to_zero_mutes() {
        let (v, m) = plan_volume(&VolumeAction::Down, 0.05, false);
        assert_eq!(v, Some(0.0));
        assert!(m);
    }

    #[test]
    fn set_clamps_and_scales() {
        assert_eq!(
            plan_volume(&VolumeAction::Set(150), 0.2, false),
            (Some(1.0), false)
        );
        assert_eq!(
            plan_volume(&VolumeAction::Set(25), 0.2, true),
            (Some(0.25), false)
        );
    }

    #[test]
    fn mute_actions_leave_volume() {
        assert_eq!(
            plan_volume(&VolumeAction::MuteToggle, 0.3, false),
            (None, true)
        );
        assert_eq!(plan_volume(&VolumeAction::MuteOn, 0.3, false), (None, true));
        assert_eq!(
            plan_volume(&VolumeAction::MuteOff, 0.3, true),
            (None, false)
        );
    }

    #[test]
    fn exec_uses_only_the_given_env_and_resolves_via_its_path() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/macos-test-tmp");
        let bin = dir.join("bin");
        std::fs::create_dir_all(&bin).expect("tmp dir");
        let out = dir.join("exec-env.txt");
        let _ = std::fs::remove_file(&out);
        // A program that only exists on the PATH we pass, not on the test's own PATH.
        let script = bin.join("windoz-exec-probe");
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\necho \"$WINDOZ_TEST|$HOME|$1\" > '{}'\n",
                out.display()
            ),
        )
        .expect("write probe");
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        exec(
            &["windoz-exec-probe".into(), "arg1".into()],
            &[
                ("PATH".into(), format!("{}:/usr/bin:/bin", bin.display())),
                ("WINDOZ_TEST".into(), "ok".into()),
            ],
        );
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !out.exists() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
        let text = std::fs::read_to_string(&out).expect("exec wrote the file");
        assert_eq!(text.trim(), "ok||arg1");
    }

    #[test]
    fn reading_volume_does_not_crash() {
        // Read-only; may be None on machines without an output device.
        let _ = read_volume();
    }
}
